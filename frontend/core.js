"use strict";
export const DIMS = [["correctness","代码正确性"],["memory_safety","内存安全"],["concurrency","并发同步"],["os_knowledge","OS 知识"],["code_quality","代码质量"]];
export const STAGES = {extract:"解压与校验",inspect:"工程识别",build:"隔离构建",static:"逐文件静态分析",kernel:"内核专项检查",ai:"AI 逐片检查",verify:"跨文件复核",score:"五维评分",report:"保存报告"};
export const STATUS = {uploading:"正在上传",running:"正在评测",completed:"评测完成",partial:"已结束 · 部分结果可用",unsupported:"无法进行源码评测",failed:"评测失败",pending:"等待执行",skipped:"已跳过"};
export const state = {records:[],selected:null,picked:null,busy:false,viewingHistoryDuringTask:false,task:null,error:"",connection:"",historyError:"",query:"",sort:"time",tab:"overview"};
const listeners = new Set();
export const onChange = fn => { listeners.add(fn); fn(); };
export const emit = () => listeners.forEach(fn => fn());
export const el = (tag,text,cls) => { const n=document.createElement(tag); if(text!=null)n.textContent=text; if(cls)n.className=cls; return n; };
export const current = () => state.records.find(r=>r.task_id===state.selected);
export const visibleRecords = () => state.records.filter(r=>r.filename.toLowerCase().includes(state.query.toLowerCase())).sort((a,b)=>state.sort==="score"?(b.review?.total_score??-1)-(a.review?.total_score??-1):(b.created_at||0)-(a.created_at||0));
const ACTIVE = "kernel-review-active-task";
const storage = { get(){try{return localStorage.getItem(ACTIVE)}catch{return null}}, set(id){try{localStorage.setItem(ACTIVE,id)}catch{}}, clear(){try{localStorage.removeItem(ACTIVE)}catch{}} };
const normalize = r => ({...r,filename:r.filename||"未命名工程",agent_steps:r.agent_steps||[],file_diagnostics:r.file_diagnostics||[],kernel_findings:r.kernel_findings||[],binary_inspection:r.binary_inspection||[]});
async function json(url,options={}) {
  const response = await fetch(url,{...options,signal:options.signal||AbortSignal.timeout(15000)});
  let data; try{data=await response.json()}catch{throw new Error(`服务返回了无法识别的响应（HTTP ${response.status}），请确认运行的是新版后端。`)}
  if(!response.ok){const e=new Error(data.message||`HTTP ${response.status}`);e.status=response.status;throw e}
  return data;
}
export function select(id){state.selected=id;state.tab="overview";if(state.busy)state.viewingHistoryDuringTask=true;emit()}
export function showTask(){state.viewingHistoryDuringTask=false;emit()}
export function pickFile(file){
  if(state.busy)return;
  state.picked=null;state.error="";
  if(file){
    if(!/\.(zip|c|h|o|ko|elf)$/i.test(file.name))state.error="请选择 ZIP、C、H、O、KO 或 ELF 文件。";
    else if(!file.size||file.size>512*1024*1024)state.error="文件不能为空，且不得超过 512 MiB。";
    else if(Array.from(file.name).length>255||/[\/\\:<>"|?*\x00-\x1f]/.test(file.name))state.error="文件名支持中文、空格和逗号，不能包含路径或控制字符，最长 255 个字符。";
    else state.picked=file;
  }
  emit();
}
function addReport(report){const rec=normalize(report);state.records=[rec,...state.records.filter(r=>r.task_id!==rec.task_id)];if(!state.viewingHistoryDuringTask){state.selected=rec.task_id;state.tab="overview";}}
export async function loadRecords(){
  try{const rows=await json("/api/reports");if(!Array.isArray(rows))throw new Error("历史记录格式错误");state.records=rows.map(normalize);if(!current())state.selected=state.records[0]?.task_id||null;state.historyError=""}
  catch(e){state.historyError="历史记录暂不可用；可以继续提交评测。"}
  emit();
}
const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));
async function watch(id){
  let retries=0;
  while(state.busy){
    try{
      const task=await json(`/api/tasks/${id}`);state.task=task;state.connection="";retries=0;emit();
      if(task.status!=="running"){
        if(task.report_url)addReport(await json(task.report_url));
        if(task.status==="failed")state.error=task.message;
        storage.clear();state.busy=false;emit();return;
      }
    }catch(e){
      if(e.status===404){
        try{const report=await json(`/api/reports/${id}`);addReport(report);state.task={...state.task,status:report.status,message:report.message||"报告已保存",report_url:`/api/reports/${id}`}}
        catch{state.task={...state.task,status:"failed",message:"任务不存在或服务已重启。请查看历史记录，或重新提交评测。"};state.error=state.task.message}
        storage.clear();state.busy=false;state.connection="";emit();return;
      }
      retries++;state.connection="与服务暂时断开，正在重连。当前执行状态尚未确认，请勿重复提交。";emit();
    }
    await pause(Math.min(1000*(retries+1),10000));
  }
}
export async function analyze(){
  if(!state.picked||state.busy)return;
  const file=state.picked;state.busy=true;state.viewingHistoryDuringTask=false;state.error="";state.connection="";
  state.task={filename:file.name,status:"uploading",message:"正在发送文件，接收完成后开始评测。",started_at:Date.now()/1000,stages:[]};emit();
  try{
    const form=new FormData();form.append("file",file);
    const result=await json("/api/tasks",{method:"POST",body:form,signal:AbortSignal.timeout(120000)});
    if(!result.task_id)throw new Error("服务未返回任务编号，请确认运行的是新版后端。");
    storage.set(result.task_id);state.task={...state.task,task_id:result.task_id,status:"running",message:"文件已接收，等待服务端执行信息。"};state.picked=null;emit();
    await watch(result.task_id);
  }catch(e){state.error=e.name==="TimeoutError"?"上传等待超时，尚未取得任务编号。请先查看历史记录，避免重复提交。":e.message;state.task={...state.task,status:"failed",message:state.error};state.busy=false;emit()}
}
export async function resume(){const id=storage.get();if(!id)return;state.busy=true;state.task={task_id:id,status:"running",message:"正在恢复任务状态…",stages:[]};emit();await watch(id)}
export function wireDrop(zone,input){
  for(const type of ["dragenter","dragover"])zone.addEventListener(type,e=>{e.preventDefault();if(!state.busy)zone.classList.add("is-drag")});
  for(const type of ["dragleave","dragend"])zone.addEventListener(type,()=>zone.classList.remove("is-drag"));
  zone.addEventListener("drop",e=>{e.preventDefault();zone.classList.remove("is-drag");if(state.busy)return;if(e.dataTransfer.files.length!==1){state.error="请一次提交一个文件。";emit();return}pickFile(e.dataTransfer.files[0])});
  input.addEventListener("change",()=>{pickFile(input.files[0]);input.value=""});
}

export async function retryReport(id,file){
  if(state.busy)return;
  state.busy=true;state.error="";emit();
  try {
    await json('/api/tasks/'+id+'/retry',{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({file})});
    storage.set(id);await watch(id);
  } catch(e){state.busy=false;state.error=e.message;emit()}
}
