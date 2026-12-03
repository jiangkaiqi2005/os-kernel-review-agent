// Browser regressions use synthetic reports and never call an AI service.
const {chromium}=require('./.cache/node_modules/playwright');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http');
const root=path.resolve(__dirname,'..'),frontend=path.join(root,'frontend');
const server=http.createServer((req,res)=>{const p=decodeURIComponent(new URL(req.url,'http://localhost').pathname);const file=path.resolve(frontend,'.'+(p==='/'?'/index.html':p));if(!file.startsWith(frontend+path.sep)){res.writeHead(403).end();return}try{res.setHeader('Content-Type',({'.html':'text/html; charset=utf-8','.js':'text/javascript','.css':'text/css','.svg':'image/svg+xml'})[path.extname(file)]||'application/octet-stream');res.end(fs.readFileSync(file))}catch{res.writeHead(404).end()}});
(async()=>{
 await new Promise(r=>server.listen(0,'127.0.0.1',r));const browser=await chromium.launch({channel:'msedge',headless:true});
 try{
 const page=await browser.newPage({viewport:{width:1440,height:1000}}),errors=[];page.on('pageerror',e=>errors.push(e.message));
 const old={task_id:'legacy',filename:'old.c',status:'partial',created_at:1,review:null,clang:null,message:'旧报告'};
 let historyFail=false,done=false,fail=false,networkFail=false,posts=0;
 const name='测试小组-操作系统大作业.zip';
 const report={task_id:'fixture',filename:name,status:'partial',created_at:1795709000,message:'已结束：部分文件缺少目标平台上下文',project:{project_type:'UniProton ARM64 工程',source_files:50,files:['作业/报告.docx','作业/_zip1/src/main.c','作业/_zip1/src/CMakeLists.txt'],build_files:['作业/_zip1/src/CMakeLists.txt'],extraction_note:'已展开 2 个 ZIP，忽略 macOS 附带条目'},coverage:{source_files:50,static_total:12,static_checked:12,static_failed:3,static_skipped:0,ai_selected_files:2,ai_total_files:12,ai_bytes:4096,ai_subset:true},review:{total_score:82,summary:'浏览器合成数据，仅用于验证页面。',scores:{correctness:18,memory_safety:15,concurrency:16,os_knowledge:17,code_quality:16},issues:[{file:'main.c',line:3,severity:'high',source:'ai',title:'资源释放',explanation:'<img src=x onerror=alert(1)>',os_knowledge:'生命周期',suggestion:'释放资源'}]},agent_steps:[{name:'test',status:'completed',message:'合成执行记录'}],build:{attempted:false,success:null,reason:'未配置隔离运行器'},file_diagnostics:[{file:'src/main.c',clang:{success:false,stderr:'header not found',issue_count:0}}],kernel_findings:[],binary_inspection:[{file:'kernel.out',format:'ELF',architecture:'AArch64',bits:64}]};
 await page.route('**/api/health',r=>r.fulfill({json:{status:'ok'}}));
 await page.route('**/api/reports',r=>historyFail?r.fulfill({status:503,json:{message:'unavailable'}}):r.fulfill({json:[old]}));
 await page.route('**/api/reports/fixture',r=>r.fulfill({json:report}));
 await page.route('**/api/tasks',r=>{posts++;return r.fulfill({status:202,json:{task_id:'fixture',status:'running'}})});
 await page.route('**/api/tasks/fixture',r=>{
  if(networkFail){networkFail=false;return r.abort()}
  const stages=Object.entries({extract:'解压完成',inspect:'识别完成',build:'跳过构建',static:'检查源文件',kernel:'等待',ai:'等待',report:'等待'}).map(([key,message],i)=>({name:key,status:done?(key==='build'?'skipped':'completed'):i<2?'completed':i===2?'skipped':i===3?'running':'pending',message}));
  return r.fulfill({json:{task_id:'fixture',filename:name,status:fail?'failed':done?'partial':'running',stage:done?'report':'static',message:fail?'ZIP 文件损坏':done?'所有阶段已结束':'正在检查 main.c',started_at:Date.now()/1000-8,updated_at:Date.now()/1000,files_done:done?12:4,files_total:12,current_file:done?null:'src/main.c',stages,report_url:done&&!fail?'/api/reports/fixture':null}})
 });
 const url=`http://127.0.0.1:${server.address().port}/`;await page.goto(url);await page.getByText('old.c',{exact:true}).first().waitFor();
 await page.locator('#file').setInputFiles({name:'内核工程.zip',mimeType:'application/zip',buffer:Buffer.from('synthetic zip')});assert(await page.locator('#analyze').isEnabled());await page.locator('#analyze').click();
 await page.waitForFunction(()=>document.getElementById('file-counter').textContent.includes('4 / 12'));assert(await page.locator('#file').isDisabled());assert.match(await page.locator('#task-title').innerText(),/逐文件静态分析/);
 await page.getByRole('button',{name:/old.c/}).click();assert.match(page.url(),/#report\/legacy/);assert.equal(await page.locator('#report-name').innerText(),'old.c');assert(await page.locator('#task-panel').isHidden());
 await page.locator('.back-link').click();assert(await page.locator('#show-task').isVisible());
 await page.locator('#show-task').click();assert(await page.locator('#task-panel').isVisible());
 await page.reload();await page.waitForFunction(()=>document.getElementById('file-counter').textContent.includes('4 / 12'));assert.equal(posts,1,'reload must resume without submitting again');
 networkFail=true;await page.locator('#connection').waitFor({state:'visible',timeout:10000});assert.match(await page.locator('#connection').innerText(),/正在重连/);assert(await page.locator('#file').isDisabled());
 done=true;await page.waitForFunction(()=>document.getElementById('report-name').textContent.includes('吴俞泓'),{timeout:15000});assert(await page.locator('#file').isEnabled());await page.locator('#open-report').click();assert.match(await page.locator('#report-status').innerText(),/已结束/);assert.equal(await page.locator('#report-content img').count(),0);
 await page.getByRole('button',{name:'覆盖与证据',exact:true}).click();assert.match(await page.locator('#report-content').innerText(),/2 \/ 12/);
 assert.equal(await page.evaluate(()=>localStorage.getItem('kernel-review-active-task')),null);
 const download=await page.locator('#dl').evaluate(async a=>(await fetch(a.href)).json());assert.equal(download.coverage.ai_subset,true);
 await page.getByRole('button',{name:'逐文件诊断',exact:true}).click();assert.match(await page.locator('#report-content').innerText(),/检查未完成/);await page.locator('#report-content summary').first().click();assert.match(await page.locator('#report-content').innerText(),/header not found/);
 await page.getByRole('button',{name:'工程结构',exact:true}).click();assert.match(await page.locator('#report-content').innerText(),/2 个 ZIP/);assert.match(await page.locator('#report-content').innerText(),/ELF/);
 await page.getByRole('button',{name:'评测概览',exact:true}).click();
 await page.locator('.back-link').click();
 fs.mkdirSync(path.join(root,'test-results'),{recursive:true});
 for(const width of [1440,1024,820,768,390,320]){
  await page.setViewportSize({width,height:1000});await page.waitForTimeout(80);
  assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),`overflow at ${width}`);
  if(width>=820){const controls=await page.locator('.upload-panel').boundingBox(),progress=await page.locator('.main-pane').boundingBox();assert(progress.y>=controls.y+controls.height,`workbench overlap at ${width}`)}
  if(width===1440||width===390)await page.screenshot({path:path.join(root,`test-results/workbench-${width}.png`),fullPage:true});
 }
 await page.locator('#file').setInputFiles({name:'bad?name.zip',mimeType:'application/zip',buffer:Buffer.from('x')});assert(await page.locator('#err').isVisible());assert(await page.locator('#analyze').isDisabled());
 fail=true;await page.locator('#file').setInputFiles({name:'broken.zip',mimeType:'application/zip',buffer:Buffer.from('x')});await page.locator('#analyze').click();await page.waitForFunction(()=>document.getElementById('err').textContent==='ZIP 文件损坏');assert(await page.locator('#file').isEnabled());assert.match(await page.locator('#task-badge').innerText(),/失败/);
 historyFail=true;await page.reload();await page.locator('#history-error').waitFor({state:'visible'});assert.match(await page.locator('#records').innerText(),/还没有评测记录/);
 assert.deepEqual(errors,[]);console.log('PASS browser: real-stage display, refresh resume, reconnect, clear terminal states, Chinese ZIP, safe report text, diagnostics, download, legacy records, failed archives, history outage, six responsive widths.');
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1}).finally(()=>server.close());
