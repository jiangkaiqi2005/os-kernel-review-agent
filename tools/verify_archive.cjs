const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
(async()=>{
 const archive=process.argv[2];if(!archive)throw new Error('Usage: node tools/verify_archive.cjs <archive.zip>');
 const base=process.env.REVIEW_URL||'http://127.0.0.1:3000';
 const form=new FormData();form.append('file',new File([fs.readFileSync(archive)],path.basename(archive),{type:'application/zip'}));
 let response=await fetch(`${base}/api/tasks`,{method:'POST',body:form});let submitted=await response.json();assert.equal(response.status,202,JSON.stringify(submitted));
 console.log('SUBMITTED',submitted.task_id);let last='',task;const snapshots=[];const deadline=Date.now()+360000;
 while(Date.now()<deadline){response=await fetch(base+submitted.status_url);assert.equal(response.status,200);task=await response.json();
  const key=`${task.status}:${task.stage}:${Math.floor((task.files_done||0)/10)}`;
  if(key!==last){console.log(task.status,task.stage,`${task.files_done}/${task.files_total}`,task.message);snapshots.push(task);last=key}
  if(task.status!=='running')break;await new Promise(r=>setTimeout(r,500));
 }
 assert.notEqual(task.status,'running','task did not finish within budget');assert.notEqual(task.status,'failed',task.message);assert(task.report_url);
 response=await fetch(base+task.report_url);assert.equal(response.status,200);const report=await response.json();
 assert(report.project.source_files>0,'nested archive must discover real sources');assert(report.file_diagnostics.length>0,'static file checks must be retained');
 assert(report.project.extraction_note.includes('2 个 ZIP'),'must expand the inner ZIP');assert(!report.project.files.some(f=>f.includes('__MACOSX')||f.split('/').some(p=>p.startsWith('._'))));
 assert(report.project.build_files.some(f=>f.endsWith('CMakeLists.txt')));assert(report.binary_inspection.some(b=>b.format==='ELF'));
 assert.equal(report.coverage.static_total,report.coverage.static_checked+report.coverage.static_skipped);
 const out=path.join(process.cwd(),'test-results');fs.mkdirSync(out,{recursive:true});fs.writeFileSync(path.join(out,'provided-archive-report.json'),JSON.stringify(report,null,2));fs.writeFileSync(path.join(out,'provided-archive-progress.json'),JSON.stringify(snapshots,null,2));
 console.log('PASS REAL ARCHIVE',JSON.stringify({task:report.task_id,status:report.status,type:report.project.project_type,files:report.project.files.length,source_files:report.project.source_files,coverage:report.coverage,binaries:report.binary_inspection.length,score:report.review?.total_score??null,message:report.message}));
})().catch(e=>{console.error(e);process.exitCode=1});
