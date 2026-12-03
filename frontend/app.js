import {retryReport,state,DIMS,STAGES,STATUS,el,onChange,current,visibleRecords,select,showTask,pickFile,analyze,loadRecords,resume,wireDrop,emit} from "./core.js";
const $=id=>document.getElementById(id);
const badge=(text,status)=>el("span",text,`badge ${status||""}`);
const status=rec=>rec.inspection?.files?.length&&!rec.review?"检查已暂停":STATUS[rec.status]||"历史评测";
const buildLabel=b=>!b?.attempted?"未执行":b.success===true?"构建成功":b.success===false?"构建失败":"构建未完成";
const formatTime=t=>t?new Date(t*1000).toLocaleString("zh-CN",{month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit",hour12:false}):"历史记录";
const heading=text=>el("h3",text,"subheading");
const REPORT_TABS=["overview","reasons","coverage","issues","evidence","diagnostics","structure","execution"];
const reportHash=(id,tab="overview")=>`#report/${encodeURIComponent(id)}/${tab}`;
function route(){
  const match=location.hash.match(/^#report\/([^/]+)(?:\/([^/]+))?$/);
  const page=!!match;
  document.body.classList.toggle("report-view",page);
  if(page){const id=decodeURIComponent(match[1]);if(state.records.some(r=>r.task_id===id))state.selected=id;state.tab=REPORT_TABS.includes(match[2])?match[2]:"overview";}
  render();
}
let lastURL=null,lastReport=null,lastTab=null,lastTaskId=null,lastTaskStatus=null;
function renderRecords(){
  const list=$("records");list.replaceChildren();$("record-count").textContent=state.records.length;
  $("history-error").textContent=state.historyError;$("history-error").hidden=!state.historyError;
  const rows=visibleRecords();
  if(!rows.length){list.append(el("li",state.query?"没有匹配的文件名。":"还没有评测记录，提交一个工程开始。","no-records"));return}
  for(const rec of rows){
    const li=el("li"),button=el("button",null,`record${state.selected===rec.task_id?" selected":""}`);button.type="button";button.setAttribute("aria-pressed",String(state.selected===rec.task_id));
    const name=el("span",rec.filename,"record-name");name.title=rec.filename;
    const bottom=el("span",null,"record-bottom");bottom.append(el("span",`${formatTime(rec.created_at)} · ${rec.status==="completed"?"已完成":rec.status==="unsupported"?"无法评测":"已结束"}`),el("span",rec.review?`${rec.review.total_score} 分${rec.inspection?.phase==="partial_score"?" · 参考":rec.coverage?.ai_subset?" · 抽样":""}`:rec.inspection?.files?.length?"待继续":"未评分","record-score"));
    button.append(name,bottom);button.addEventListener("click",()=>{select(rec.task_id);location.hash=reportHash(rec.task_id)});li.append(button);list.append(li);
  }
}
function renderTask(){
  const task=state.task;$("task-panel").hidden=!task||state.viewingHistoryDuringTask;if(!task)return;
  const paused=task.status==="partial" && !task.message?.startsWith("部分覆盖参考分") && (task.preview?.ai_total>0 || task.message?.startsWith("检查已暂停"));
  $("task-badge").textContent=paused?"检查已暂停":STATUS[task.status]||task.status;$("task-badge").className=`badge ${task.status}`;
  $("task-title").textContent=paused?"检查已暂停":task.status==="running"?(STAGES[task.stage]||"准备评测"):task.status==="uploading"?"正在上传工程":STATUS[task.status]||"任务已结束";
  $("task-name").textContent=task.filename||"正在恢复任务";$("activity").textContent=task.message;
  $("connection").textContent=state.connection;$("connection").hidden=!state.connection;
  const steps=task.stages||[];$("task-details").hidden=!steps.length;
  $("task-stage-count").textContent=steps.filter(s=>s.status==="completed").length+" 项成功 · "+steps.filter(s=>s.status==="skipped").length+" 项跳过 · "+steps.filter(s=>s.status==="failed").length+" 项失败";

  const list=$("stages");list.replaceChildren();
  for(const step of steps){const li=el("li",null,`stage ${step.status}`);li.append(el("span",null,"stage-dot"),el("span",STAGES[step.name]||step.name,"stage-name"),el("span",step.status==="pending"?"等待前序阶段":step.message,"stage-message"));li.setAttribute("aria-label",`${STAGES[step.name]||step.name}：${STATUS[step.status]||step.status}，${step.message}`);list.append(li)}
  $("file-progress").hidden=!task.files_total;$("file-counter").textContent=`${task.files_done||0} / ${task.files_total||0} 个文件`;
  $("progress").max=task.files_total||1;$("progress").value=task.files_done||0;$("current-file").textContent=task.current_file||"";$("current-file").title=task.current_file||"";
  if(task.task_id!==lastTaskId||task.status!==lastTaskStatus){$("task-details").open=task.status==="running";lastTaskId=task.task_id;lastTaskStatus=task.status}
  const live=$("live-preview"),pv=task.preview;
  const expanded=new Set([...live.querySelectorAll("details[open]")].map(d=>d.querySelector(".path")?.textContent));
  live.replaceChildren();
  if(pv && (task.status==="running" || paused)){
    live.append(heading(pv.project||"检查进度"),el("p",`Clang 分析单元 ${task.files_done||0}/${task.files_total||0}　·　AI 源码文件 ${pv.ai_done||0}/${pv.ai_total??"—"}`));
    if(pv.piece_counts)live.append(el("p",pieceSummary(pv.piece_counts)));
    if(pv.structure?.length)live.append(detail("已识别工程结构",pv.structure.join("\n"),pv.structure.length+" 项"));
    if(pv.diagnostics?.length)live.append(detail("Clang 诊断预览",pv.diagnostics.map(([f,n,ok])=>f+" · "+(ok?n+" 项诊断":"工具检查未完成")).join("\n"),"已更新"));
    if(pv.latest_diagnostic?.text)live.append(el("pre",pv.latest_diagnostic.text));
    if(pv.partial_files?.length)live.append(detail("片段进度",pv.partial_files.map(([f,a,b])=>f+" · "+a+"/"+b+" 段").join("\n"),"未完成文件"));
    if(pv.read_files?.length)live.append(detail("已读源码预览",pv.read_files.join("\n"),"已检查"));
    for(const e of pv.samples||[])live.append(el("p",({support:"支持证据",issue:"初步问题",question:"自动复核疑点"})[e.kind]+" · "+e.file+":"+e.line+" · "+e.detail));
  }
  for(const d of live.querySelectorAll("details")) d.open=expanded.has(d.querySelector(".path")?.textContent);
  renderElapsed();
}
function renderElapsed(){
  const task=state.task;if(!task?.started_at){$("elapsed").textContent="";return}
  const end=state.busy?Date.now()/1000:task.updated_at||Date.now()/1000;
  const seconds=Math.max(0,Math.floor(end-task.started_at));$("elapsed").textContent=`${state.busy?"已等待":"任务用时"} ${Math.floor(seconds/60)}分${String(seconds%60).padStart(2,"0")}秒`;
}
function overview(rec,container){
  const review=rec.review,coverage=rec.coverage;
  if(state.tab==="overview"){
  const summary=el("div",null,"score-summary"),total=el("div",null,"score-total");total.append(document.createTextNode(review?String(review.total_score):"—"),el("small"," / 100"),el("span",review?(rec.inspection?(rec.inspection.phase==="partial_score"?"部分覆盖参考分":rec.build?.attempted?"工程评审分 · "+buildLabel(rec.build):"源码评审分 · 实际构建未验证"):coverage?.ai_subset?"选定源码抽样评分":"AI 综合评分"):rec.inspection?"不完整报告 · 暂无正式总分":"本次未生成 AI 评分","muted"));
  summary.append(total,el("p",review?.summary?.split("\n")[0]||"已有工具结果会独立保留。未生成评分不等于仍在等待；请查看本次执行记录中的失败或跳过原因。"));container.append(summary);
  const dims=el("div",null,"dimensions");for(const[key,label]of DIMS){const d=el("div",null,"dimension"),bar=el("div",null,"bar"),fill=el("i");fill.style.width=`${Math.min(100,Math.max(0,(review?.scores?.[key]||0)*5))}%`;bar.append(fill);d.append(el("span",label),el("b",review?.scores?.[key]??"—"),bar);dims.append(d)}container.append(dims);
  }
  if(state.tab==="reasons"){
    const lines=review?.summary?.split("\n").slice(1).filter(Boolean)||[];
    container.append(heading("五维评分理由"));
    if(!lines.length)container.append(el("p","这份报告没有单独记录分项理由。","muted"));
    for(const line of lines){const item=el("section",null,"reason-card");const separator=line.indexOf("：");item.append(el("h3",separator>0?line.slice(0,separator):"评分依据"),el("p",separator>0?line.slice(separator+1):line));container.append(item)}
  }
  if(state.tab==="coverage"){
  container.append(heading("本次评测覆盖范围"));
  const dl=el("dl",null,"coverage");
  const facts=[["工程识别",`${rec.project?.project_type||"旧版报告"} · ${rec.project?.source_files??"—"} 个 C/H 文件`],["逐文件静态检查",coverage?.static_total?`${coverage.static_checked} / ${coverage.static_total} 个分析单元，${coverage.static_failed} 个未完成`:(rec.file_diagnostics.length?`${rec.file_diagnostics.length} 个文件`:rec.clang?"历史报告未记录逐文件覆盖范围":"无可用静态检查结果")],rec.inspection?["AI 源码文件",coverage.ai_selected_files+" / "+coverage.ai_total_files+" 个文件"]:["AI 输入范围",coverage?.ai_total_files?`${coverage.ai_selected_files} / ${coverage.ai_total_files} 个分析单元 · ${(coverage.ai_bytes/1024).toFixed(1)} KiB${coverage.ai_subset?" · 抽样":""}${review?"":" · 未生成评分"}`:"历史报告未记录覆盖范围"],["真实构建",buildLabel(rec.build)]];
  for(const[key,value]of facts){const div=el("div");div.append(el("dt",key),el("dd",value));dl.append(div)}container.append(dl);
  if(state.tab==="coverage"&&rec.inspection){
    const counts=[0,0,0];for(const f of rec.inspection.files)for(const p of f.parts)counts[p.result!=null?0:p.error?1:2]++;
    container.append(el("p",pieceSummary(counts),"callout"));
    if(review&&rec.inspection.phase==="partial_score")container.append(retryButton(rec,"补查缺失片段并更新评分"));
    if(!review&&rec.inspection.files.length){
      const phase=rec.inspection.phase;
      container.append(el("p",phase==="score"?"源码已读完，评分待恢复":phase==="verify"?"上次自动评测中断，可沿用已保存的源码检查结果":"源码检查尚有缺口，复核与评分待执行","muted"),retryButton(rec,phase==="score"?"继续评分":phase==="verify"?"重新运行智能评测":"继续检查"));
    }
  }
  }
  if(state.tab==="evidence"){
  if(rec.inspection){
    const ledger=el("details",null,"detail");ledger.append(el("summary","逐文件 AI 覆盖与证据"));
    for(const f of rec.inspection.files){
      const done=f.parts.filter(p=>Array.isArray(p.result)).length;
      const lines=f.parts.map(p=>"行 "+p.from+"–"+p.to+" · "+(p.result?(p.result.map(e=>e.kind+" L"+e.line+" "+e.quote+" · "+e.detail).join("\n")||"已检查，无记录项"):p.error||"待检查"));
      const row=detail(f.file,[f.error,...lines].filter(Boolean).join("\n"),done+"/"+f.parts.length+" 段");
      if(f.error||done<f.parts.length)row.append(retryButton(rec,"重试此文件",f.file));
      ledger.append(row);
    }
    container.append(ledger);
    for(const [origin,d] of Object.entries(rec.inspection.verified||{})) container.append(detail(origin,d.reason+(d.file?"\n"+d.file+":"+d.line+" "+d.quote:""),({confirmed:"已确认",dismissed:"已排除",unresolved:"证据不足 · 未扣分"})[d.status]));
  } else container.append(el("p","这份报告没有逐文件 AI 证据。","muted"));
  }
  if(state.tab==="coverage"){
  if(coverage?.ai_subset)container.append(el("p","大工程采用 64 KiB 内的完整源码文件抽样。AI 评分和建议仅适用于选定文件；静态检查覆盖范围单独计算。","callout warning"));
  if(rec.build)container.append(el("p",rec.build.reason,"callout"));
  const key=rec.project?.project_key;
  const previous=state.records.filter(r=>r.task_id!==rec.task_id&&(key?r.project?.project_key===key:r.filename===rec.filename)&&(r.created_at||0)<(rec.created_at||Infinity)).sort((a,b)=>(b.created_at||0)-(a.created_at||0))[0];
  if(review&&previous?.review){container.append(el("p",`同一工程上次评分 ${previous.review.total_score}，本次 ${review.total_score}。请先比较两次覆盖范围，再判断变化。`,"callout"))}
  }
  if(state.tab==="issues"){
  const issues=review?.issues||[];container.append(heading(`AI 问题与建议 · ${issues.length} 项`));
  if(!issues.length)container.append(el("p",review?"本次 AI 未报告缺陷；这不代表工程在所有场景下都安全。":"AI 建议未生成，请查看执行记录。","muted"));
  for(const issue of issues){const card=el("article",null,"issue"),top=el("div",null,"issue-top");top.append(badge(({high:"高风险",medium:"中风险",low:"低风险"})[issue.severity]||issue.severity,issue.severity),el("h3",issue.title));card.append(top,el("p",`${issue.file||rec.filename}:${issue.line} · ${issue.source==="clang"?"Clang 证据":"AI 推断"}`,"issue-location"));for(const[label,value]of[["原因",issue.explanation],["OS 知识点",issue.os_knowledge],["修改建议",issue.suggestion]]){const p=el("p");p.append(el("b",label),document.createTextNode(value||""));card.append(p)}container.append(card)}
  if(rec.kernel_findings.length){container.append(heading(`内核专项检查 · ${rec.kernel_findings.length} 项`),el("p","以下为源码规则线索，不等同于已验证的运行缺陷。","muted"));for(const item of rec.kernel_findings.slice(0,60)){const card=el("article",null,"issue");card.append(el("h3",item.rule),el("p",`${item.file}:${item.line}`,"issue-location"),el("p",`${item.message} 建议：${item.suggestion}`));container.append(card)}if(rec.kernel_findings.length>60)container.append(el("p","更多规则结果请下载完整 JSON。","muted"))}
  }
}
function pieceSummary([saved,failed,pending]){return [saved+" 段已保存",failed+" 段待补查",pending+" 段待检查"].join(" · ")}
function retryButton(rec,label,file){const b=el("button",label);b.type="button";b.addEventListener("click",()=>retryReport(rec.task_id,file));return b}
function detail(title,text,label,kind){const d=el("details",null,"detail"),summary=el("summary");summary.append(el("span",title,"path"),badge(label,kind));d.append(summary,el("pre",text||"无输出"));return d}
function diagnostics(rec,container){
  container.append(el("p","“检查未完成”可能来自缺失头文件、目标架构、语法或工具错误，不代表没有缺陷。","callout"));
  const rows=rec.file_diagnostics.length?rec.file_diagnostics:rec.clang?[{file:rec.filename,clang:rec.clang}]:[];
  if(!rows.length)container.append(el("p","本次没有静态分析结果，请在执行记录中查看原因。","callout warning"));
  for(const d of rows){const c=d.clang||{},label=c.success?`${c.issue_count||0} 项诊断`:"检查未完成";const item=detail(d.file,[c.stderr,c.stdout].filter(Boolean).join("\n\n"),label,c.success?"completed":"failed");container.append(item)}
  if(rec.build){container.append(heading("隔离构建日志"),el("p",rec.build.reason,"muted"));if(rec.build.stdout||rec.build.stderr)container.append(el("pre",[rec.build.stdout,rec.build.stderr].filter(Boolean).join("\n\n")))}
}
function structure(rec,container){
  const p=rec.project;if(!p){container.append(el("p","这份历史报告尚未记录工程结构。","muted"));return}
  container.append(el("p",p.extraction_note||"历史报告未记录解压统计。","callout"),heading(`工程文件 · ${(p.files||[]).length} 个`),el("pre",(p.files||[]).join("\n")||"没有文件列表"));
  for(const[label,rows]of[["AI 选定源码文件",rec.coverage?.ai_files],["构建配置",p.build_files],["构建宏",p.build_context?.defines],["工具链线索",p.build_context?.toolchain_hints],["缺失本地头文件",p.dependencies?.missing_local_includes]])if(rows?.length)container.append(heading(label),el("pre",rows.join("\n")));
  if(p.excluded_files?.length){container.append(heading(`排除清单 · ${p.excluded_files.length} 个附件/缓存`),el("p","这些条目未解压，不纳入源码评分；完整原包保留。","muted"),el("pre",p.excluded_files.map(item=>`${item.file} · ${item.reason} · ${(item.bytes/1024/1024).toFixed(2)} MiB`).join("\n")))}
  container.append(heading(`编译产物检查 · ${rec.binary_inspection.length} 个`));
  if(!rec.binary_inspection.length)container.append(el("p","未发现受支持的编译产物。","muted"));
  for(const binary of rec.binary_inspection.slice(0,24)){
    const card=el("article",null,"binary-card"),title=el("div",null,"binary-card-title");
    title.append(el("h3",binary.file),badge(binary.format));card.append(title);
    const facts=el("dl",null,"binary-facts");
    for(const [label,value] of [["架构",binary.architecture||"未知"],["位数",binary.bits?`${binary.bits} 位`:"未知"],["符号数",binary.symbol_count==null?"未找到符号表":String(binary.symbol_count)]]){
      const row=el("div");row.append(el("dt",label),el("dd",value));facts.append(row)
    }
    card.append(facts);
    const sections=binary.section_names||[],symbols=binary.symbol_preview||[];
    card.append(el("p",`节：${sections.length?sections.slice(0,10).join("、")+(sections.length>10?` 等 ${sections.length} 个`:""):"未找到可解析的节"}`));
    card.append(el("p",`符号预览：${symbols.length?symbols.slice(0,10).join("、"):"无"}`));
    if(binary.undefined_symbols?.length)card.append(el("p",`未定义符号：${binary.undefined_symbols.slice(0,10).join("、")}`));
    if(binary.note)card.append(el("p",binary.note,"muted"));
    if(sections.length>10||symbols.length>10)card.append(detail("查看全部已记录的节与符号预览",`节：${sections.join("、")}\n\n符号预览：${symbols.join("、")}`,"展开"));
    container.append(card);
  }
  if(rec.binary_inspection.length>24)container.append(el("p","其余编译产物详情见完整 JSON 报告。","muted"));
}
function execution(rec,container){
  const list=el("ol",null,"exec-list");for(const step of rec.agent_steps){const li=el("li");li.append(badge(STATUS[step.status]||step.status,step.status),el("p",step.message));list.append(li)}container.append(list);
}
function renderReport(){
  const rec=current();$("empty").hidden=!!rec;$("report").hidden=!rec;$("dl").hidden=!rec;
  if(!rec){lastReport=null;return}
  if(rec===lastReport&&state.tab===lastTab)return;
  $("report-status").textContent=status(rec);$("report-status").className=`badge ${rec.status}`;$("report-time").textContent=formatTime(rec.created_at);$("report-name").textContent=rec.filename;
  $("report-message").textContent=rec.message||(rec.status==="completed"?"本次评测已结束。结果供课程学习和代码检查参考。":"本次执行已经结束；可用结果与未完成项目见下方。");
  for(const button of $("tabs").querySelectorAll("button"))button.setAttribute("aria-pressed",String(button.dataset.tab===state.tab));
  const body=$("report-content");body.replaceChildren();({overview,reasons:overview,coverage:overview,issues:overview,evidence:overview,diagnostics,structure,execution}[state.tab]||overview)(rec,body);
  const page=REPORT_TABS.indexOf(state.tab);$("page-count").textContent=`${page+1} / ${REPORT_TABS.length}`;$("prev-page").disabled=page<=0;$("next-page").disabled=page>=REPORT_TABS.length-1;
  if(rec!==lastReport){if(lastURL)URL.revokeObjectURL(lastURL);lastURL=URL.createObjectURL(new Blob([JSON.stringify(rec,null,2)],{type:"application/json"}));$("dl").href=lastURL;$("dl").download=`${rec.filename.replace(/\.[^.]+$/,"")}-report.json`}
  lastReport=rec;lastTab=state.tab;
}
function render(){
  const rec=current();$("report-entry").hidden=!rec;$("entry-name").textContent=rec?.filename||"";
  $("filename").textContent=state.picked?.name||"尚未选择文件";$("filesize").textContent=state.picked?`${(state.picked.size/1024/1024).toFixed(2)} MiB`:"";
  $("analyze").disabled=state.busy||!state.picked;$("analyze").firstChild.textContent=state.busy?"评测进行中，请稍候 ":"开始工程评测 ";$("file").disabled=state.busy;
  $("show-task").hidden=!(state.task&&state.viewingHistoryDuringTask);
  $("err").textContent=state.error;$("err").hidden=!state.error;
  renderTask();renderRecords();renderReport();
}
wireDrop($("drop"),$("file"));$("analyze").addEventListener("click",analyze);$("show-task").addEventListener("click",showTask);$("refresh").addEventListener("click",loadRecords);$("open-report").addEventListener("click",()=>{if(current())location.hash=reportHash(current().task_id)});
$("q").addEventListener("input",e=>{state.query=e.target.value;renderRecords()});$("sort").addEventListener("change",e=>{state.sort=e.target.value;renderRecords()});
$("tabs").addEventListener("click",e=>{const button=e.target.closest("button[data-tab]");if(button&&current())location.hash=reportHash(current().task_id,button.dataset.tab)});
for(const [id,step] of [["prev-page",-1],["next-page",1]])$(id).addEventListener("click",()=>{if(current()){const next=REPORT_TABS[REPORT_TABS.indexOf(state.tab)+step];if(next)location.hash=reportHash(current().task_id,next)}});
addEventListener("hashchange",route);
async function health(){try{const r=await fetch("/api/health",{signal:AbortSignal.timeout(5000)});if(!r.ok)throw 0;$("service").textContent="本地服务已连接";$("service").className="service online"}catch{$("service").textContent="本地服务未连接";$("service").className="service offline"}}
onChange(render);await loadRecords();route();resume();health();setInterval(renderElapsed,1000);setInterval(health,15000);
