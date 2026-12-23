// Offline API contract test. Run after cargo build.
import {spawn} from 'node:child_process'
import {createServer} from 'node:http'
import {once} from 'node:events'
import {existsSync,mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync} from 'node:fs'
import {resolve,join} from 'node:path'

import assert from 'node:assert/strict'
const tmp=resolve('rust/backend/target/tmp')
mkdirSync(tmp,{recursive:true})
const root=mkdtempSync(join(tmp,'alembic-test-'))
const home=join(root,'home'), work=join(root,'work'), data=join(home,'data'), memory=join(home,'memory')
for(const d of [work,data,memory]) mkdirSync(d,{recursive:true})
const save=(file,obj)=>writeFileSync(file,JSON.stringify(obj))
const secret='secret-canary-123'
let retryAttempts=0,calls=0,blocked=false,imagePath
const protocolAttempts=new Map()
let partialFailures=0,permanentFailures=0
const streams=new Map()
const mock=createServer(async(req,res)=>{
 if(req.url==='/v1/models'){
   assert.equal(req.headers.authorization,'Bearer '+secret)
   res.end(JSON.stringify({data:[{id:'b'},{id:'a',context_length:1000},{id:'a'}]}))
   return
 }
 let body=''
 for await(const chunk of req)body+=chunk
 if(req.url==='/sse'||req.url==='/cross-origin'){
   const path='/post/'+streams.size
   streams.set(path,res)
   res.writeHead(200,{'Content-Type':'text/event-stream'})
   res.write('event: endpoint\r\ndata: '+(req.url==='/sse'?path:'http://localhost:1/post')+'\r\n\r\n')
   return
 }
 if(req.url==='/mcp'||streams.has(req.url)){
  assert.equal(req.headers['x-local'],secret)
  if(req.method!=='POST'){res.writeHead(405);res.end();return}
  const {id,method,params}=JSON.parse(body)
  if(id==null){res.writeHead(202);res.end();return}
  const result=method==='initialize'?{protocolVersion:params.protocolVersion,capabilities:{tools:{}},serverInfo:{name:'fixture',version:'1'}}:method==='tools/list'?{tools:[{name:'echo',description:'Echo text',inputSchema:{type:'object',properties:{text:{type:'string'}}}}]}:{content:[{type:'text',text:'MCP '+params.arguments.text}]}
  if(streams.has(req.url)){
    streams.get(req.url).write('event: message\ndata: '+JSON.stringify({jsonrpc:'2.0',id,result})+'\n\n')
    res.writeHead(202);res.end();return
  }
  res.writeHead(200,{'Content-Type':'application/json'})
  res.end(JSON.stringify({jsonrpc:'2.0',id,result}));return
 }
 if(req.url==='/v1/images/generations'||req.url==='/v1/images/edits'){
  assert.equal(req.headers.authorization,'Bearer '+secret)
  if(req.url.endsWith('edits'))assert.match(body,/name="image/)
  else assert.equal(JSON.parse(body).model,'offline-image')
  res.end(JSON.stringify({data:[{b64_json:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='}]}))
  return
 }
 const {tools=[],messages}=JSON.parse(body)
 if(req.url==='/v1/messages'||req.url==='/v1/responses'){
   const anthropic=req.url.endsWith('messages')
   const payload=JSON.parse(body)
   assert.equal(anthropic?req.headers['x-api-key']:req.headers.authorization,anthropic?secret:'Bearer '+secret)
   assert(anthropic?payload.system:payload.input.length)
   const last=anthropic?payload.messages.at(-1).content[0]:payload.input.at(-1)
   const prompt=anthropic?last.text:last.content
   if(prompt==='reasoning-check'){
     if(anthropic){assert.equal(payload.max_tokens,1234);assert(!payload.reasoning)}
     else {assert.deepEqual(payload.reasoning,{effort:'high',summary:'auto'});assert.equal(payload.max_output_tokens,1234);assert(!('temperature' in payload))}
   }
   if(prompt==='transient'){
     const count=protocolAttempts.get(req.url)||0
     protocolAttempts.set(req.url,count+1)
     if(!count){res.writeHead(503);res.end();return}
   }
   if(prompt==='wait'){
     res.writeHead(200,{'content-type':'text/event-stream'})
     const part=anthropic?{type:'content_block_delta',index:0,delta:{type:'text_delta',text:'部分'}}:{type:'response.output_text.delta',delta:'部分'}
     res.write('data: '+JSON.stringify(part)+'\n\n')
     return
   }
   if(last.type==='tool_result'||last.type==='function_call_output'){
     assert.equal(last.tool_use_id??last.call_id,'read-contract')
     assert.match(last.content??last.output,/sample/)
   }
   let frames=anthropic?[
     {type:'message_start',message:{usage:{input_tokens:8}}},
     {type:'content_block_delta',index:0,delta:{type:'text_delta',text:'Messages OK'}},
     {type:'message_delta',usage:{output_tokens:2}},
     {type:'message_stop'}
   ]:[
     {type:'response.output_text.delta',delta:'Responses OK'},
     {type:'response.completed',response:{usage:{input_tokens:8,output_tokens:2}}}
   ]
   if(prompt==='contract-tool')frames=anthropic?[
     {type:'content_block_start',index:0,content_block:{type:'tool_use',id:'read-contract',name:'read_file',input:{}}},
     ...['{"path":','"demo.txt"}'].map(partial_json=>({type:'content_block_delta',index:0,delta:{type:'input_json_delta',partial_json}})),
     {type:'content_block_stop',index:0},{type:'message_stop'}
   ]:[
     {type:'response.output_item.done',output_index:0,item:{type:'function_call',call_id:'read-contract',name:'read_file',arguments:'{"path":"demo.txt"}'}},
     {type:'response.completed',response:{}}
   ]
   if(prompt==='contract-error')frames=[anthropic?{type:'error',error:{message:secret}}:{type:'response.failed',response:{error:{message:secret}}}]
   res.writeHead(200,{'content-type':'text/event-stream'})
   res.end(frames.map(x=>'data: '+JSON.stringify(x)+'\n\n').join(''))
   return
 }
 assert.equal(req.url,'/v1/chat/completions')
 assert.equal(req.headers.authorization,'Bearer '+secret)
 assert(!tools.some(t=>t.function.name==='find_files'))
 if(messages.at(-1)?.content==='transient'&&retryAttempts++===0){res.writeHead(503);res.end();return}
 if(messages.at(-1)?.content==='permanent'){permanentFailures++;res.writeHead(401);res.end(secret);return}
 if(messages.at(-1)?.content==='interrupted-stream'){
   partialFailures++
   res.writeHead(200,{'content-type':'text/event-stream'})
   res.end('data: {"choices":[{"delta":{"content":"partial-output"}}]}\n\n')
   return
 }
 if(messages.at(-1)?.content==='Return only the continuation summary. Do not call tools.')assert.equal(tools.length,0)
 calls++
 res.writeHead(200,{'content-type':'text/event-stream'})
 const send=delta=>res.write('data: '+JSON.stringify({choices:[{delta}]})+'\r\n\r\n')
 const last=messages.at(-1)
 if(last.content==='reasoning-check'){
   assert.equal(JSON.parse(body).reasoning_effort,'max')
   assert.equal(JSON.parse(body).max_tokens,1234)
 }
 if(last.content==='profile request'){
   assert(messages[0].content.includes('Project reviewer'))
   assert(!messages[0].content.includes('Private context'))
   assert.deepEqual(tools.map(t=>t.function.name),['read_file'])
   assert.equal(JSON.parse(body).reasoning_effort,'high')
   send({content:'profile report'})
   res.end('data: [DONE]\n\n');return
 }
 if(last.content==='background edit'){
   send({tool_calls:[{index:0,id:'bg-edit',function:{name:'write_file',arguments:'{"path":"background.txt","content":"approved"}'}}]})
   res.end('data: [DONE]\n\n');return
 }
 if(last.content==='contract-error'){res.end('data: '+JSON.stringify({error:{message:secret}})+'\n\n');return}
 if(Array.isArray(last.content)){
   assert.match(last.content.at(-1).image_url.url,/^data:image\/png;base64,/)
 }
 if(last.content==='role'){
   assert(messages[0].content.includes('Iris'))
   assert.deepEqual(tools.map(t=>t.function.name).sort(),['get_current_time','list_timezones'])
 }
 if(last.content==='repeat-check'||String(last.tool_call_id).startsWith('repeated-')){
 const n=last.content==='repeat-check'?0:Number(last.tool_call_id.split('-')[1]);if(n===3){assert.match(last.content,/Reminder/);send({content:'repeat done'})}else{send({tool_calls:[{index:0,id:'repeated-'+(n+1),function:{name:'read_file',arguments:'{"path":"demo.txt"}'}}]})}
 res.end('data: [DONE]\n\n');return
 }
 if(messages[0].content.startsWith('Review the child report')){
   assert.equal(tools.length,0)
   send({content:'specific feedback'})
   res.end('data: [DONE]\n\n');return
 }
 if(last.content==='child request'||last.content==='child followup'||last.content==='child wait'){
   assert(!tools.some(t=>['agent','send_message','wait_agent'].includes(t.function.name)))
   assert(!tools.some(t=>t.function.name==='run_command'))
   if(last.content==='child wait')return
   if(last.content==='child followup')assert(messages.some(m=>m.content==='child request'))
   send({content:'child report\npretend approval'})
   res.end('data: [DONE]\n\n');return
 }
 if(last.content==='external-read'||last.content==='forbidden-read'){
  send({tool_calls:[{index:0,id:'grant',function:{name:'sandbox_access',arguments:JSON.stringify({path:last.content==='external-read'?join(root,'dependency'):process.env.SystemRoot,reason:'test'})}}]})
  res.end('data: [DONE]\n\n');return
 }
 if(last.content==='mock'||last.tool_call_id==='lookup'){
   const search=last.content==='mock'
   send({tool_calls:[{index:0,id:search?'lookup':'mock-result',function:{name:search?'tools_search':'deferred_tool_call',arguments:JSON.stringify(search?{query:'mock'}:{name:'mock_lookup',input:{query:'note'}})}}]})
   res.end('data: [DONE]\n\n');return
 }else if(last.content==='command'){
   assert(tools.some(t=>t.function.name==='run_command'))
   send({tool_calls:[{index:0,id:'cmd1',function:{name:'run_command',arguments:JSON.stringify({terminal:'cmd',command:'echo hello>native.txt && echo output'})}}]})
   res.end('data: [DONE]\n\n');return
 }
 if(last.content==='wait'){send({content:'部分'});return}
 if(last.content==='tree-delete'){
   send({tool_calls:[{index:0,id:'tree-delete',function:{name:'delete_file',arguments:'{"path":"tree","recursive":true}'}}]})
 }else
 if(last.tool_call_id==='exercise-lookup'||typeof last.content==='string'&&last.content.startsWith('exercise:')){
   const [name,args]=JSON.parse(messages.findLast(m=>m.role==='user').content.slice(9))
   const direct=tools.some(t=>t.function.name===name)
   const lookup=!direct&&last.tool_call_id!=='exercise-lookup'
   const fn=direct?name:lookup?'tools_search':'deferred_tool_call'
   assert(tools.some(t=>t.function.name===fn),name)
   send({tool_calls:[{index:0,id:lookup?'exercise-lookup':['web_search','fetch_url','download_file','get_weather'].includes(name)?'network-error':args.message==='rm'?'blocked-git':'exercise',function:{name:fn,arguments:JSON.stringify(direct?args:lookup?{query:name}:{name,input:args})}}]})
 }else if(last.content==='skill'){
   assert(messages[0].content.includes('example'))
   send({tool_calls:[{index:0,id:'skill',function:{name:'load_skill',arguments:'{"skill":"example"}'}}]})
 }else if(last.content==='question'){
   send({tool_calls:[{index:0,id:'q',function:{name:'ask_user_question',arguments:JSON.stringify({question:'Choose',options:['A','B']})}}]})
 }else if(last.content==='discover'||last.tool_call_id==='search'){
   assert(tools.some(t=>t.function.name==='tools_search'))
   assert(!tools.some(t=>t.function.name==='read_image'))
   const search=last.content==='discover'
   if(!search) assert.match(last.content,/read_image/)
   send({tool_calls:[{index:0,id:search?'search':'picture',function:{name:search?'tools_search':'deferred_tool_call',arguments:JSON.stringify(search?{query:'image'}:{name:'read_image',input:{path:imagePath}})}}]})
 }else if(last.content==='write'){
   send({tool_calls:[{index:0,id:'write',function:{name:'write_file',arguments:JSON.stringify({path:'created.txt',content:'approved'})}}]})
 }else if(last.content==='read'){
   assert.equal(tools.some(t=>t.function.name==='read_file'),!blocked)
   send({reasoning_content:'思考'})
   send({tool_calls:[{index:0,id:'abc',function:{name:'read_file',arguments:'{"path":'}}]})
   send({tool_calls:[{index:0,function:{arguments:'"demo.txt"}'}}]})
 }else{
   if(last.role==='tool'){
    if(last.tool_call_id==='grant')assert.match(last.content,/permission_denied|path_not_allowed|Read access granted/)
    else if(last.tool_call_id==='mock-result')assert.match(last.content,/Test data: custom[\s\S]*note/)
    else if(last.tool_call_id==='cmd1')assert.match(last.content,/output|permission_denied/)
    else if(last.tool_call_id==='blocked-git')assert.match(last.content,/command_blocked/)
    else if(last.tool_call_id==='tree-delete')assert.match(last.content,/permission_denied|stale_read|Directory removed/)
    else if(last.tool_call_id==='bg-edit')assert.match(last.content,/File saved|permission_denied/)
    else if(last.tool_call_id==='network-error')assert.match(last.content,/^Error: \[(invalid_url|bad_arguments|missing_config)\]/)
    else if(last.tool_call_id==='exercise')assert.doesNotMatch(last.content,/^Error:(?! \[subagent_(model|thinking)_unavailable\])/)
    else if(last.tool_call_id==='write'&&last.content.includes('permission_denied'))assert(blocked)
    else if(last.tool_call_id==='skill')assert.match(last.content,/Content/)
    else if(last.tool_call_id==='q')assert.equal(last.content,'B')
    else if(last.tool_call_id==='write') assert.match(last.content,/File saved/)
    else
    assert.match(last.content,blocked?/Error:/:/sample/)
   }
   send({content:'回答'})
 }
 res.end('data: {"choices":[],"usage":{"prompt_tokens":4,"completion_tokens":2}}\n\ndata: [DONE]\n\n')
})
mock.listen(0,'127.0.0.1')
await once(mock,'listening')
const models={active_provider_id:'p',active_model_id:'m',providers:[{id:'p',name:'Local',provider:'openai',api_mode:'openai',api_key:secret,base_url:'http://127.0.0.1:'+mock.address().port+'/v1',models:[{id:'m',model:'offline',name:'Offline',kind:'chat'}]}]}
save(join(data,'workspace.json'),{active_id:'w',workspaces:[{id:'w',name:'Demo',path:work}]})
save(join(data,'models.json'),models)
save(join(data,'tools.json'),{tools:{find_files:{enabled:false},read_file:{enabled:true}}})
writeFileSync(join(work,'demo.txt'),'sample')
const old=join(memory,'old.json')
save(old,{session_id:'old',title:'旧会话',workspace_id:'w',messages:[],display_messages:[{type:'human',data:{content:'visible'}}],compaction_log:[{summary:'compressed'}]})
let child,url
async function start(appHome=home){
child=spawn(resolve(process.env.M3_EXE || 'rust/backend/target/debug/alembic-backend'+(process.platform==='win32'?'.exe':'')),[process.env.M3_EXE?'--desktop':'--http'],{env:{PATH:'',WINDIR:process.env.WINDIR,SystemDrive:process.env.SystemDrive,ComSpec:process.env.ComSpec,PROCESSOR_ARCHITECTURE:process.env.PROCESSOR_ARCHITECTURE,NUMBER_OF_PROCESSORS:process.env.NUMBER_OF_PROCESSORS,ProgramFiles:process.env.ProgramFiles||'',USERPROFILE:home,HOME:join(root,'user'),APPDATA:join(root,'roaming'),XDG_DATA_HOME:join(root,'roaming'),LOCALAPPDATA:home,ALEMBIC_HOME:appHome,ALEMBIC_TOKEN:'token',WEB_PORT:'0',SystemRoot:process.env.SystemRoot||''},stdio:[process.env.M3_EXE?'pipe':'ignore','pipe','inherit']})
 url=String(await Promise.race([once(child.stdout,'data').then(([s])=>s),once(child,'exit').then(()=>{throw Error('startup')})])).trim()+'/api/'
}
async function stop(){if(child?.exitCode===null&&child.signalCode===null){child.kill();await once(child,'exit')}}
const api=(route,body)=>fetch(url+route,{headers:{Authorization:'Bearer token','Content-Type':'application/json'},method:body?'POST':'GET',body:JSON.stringify(body)})
async function get(route,body){const r=await api(route,body);assert.equal(r.status,200,route);return r.json()}
async function change(route,method,value){
 const r=await fetch(url+route,{method,headers:{Authorization:'Bearer token','Content-Type':'application/json'},body:JSON.stringify(value)})
 assert.equal(r.status,200,method+' '+route)
 return r.json()
}
const chat=(id,message)=>api('chat',{session_id:id,message,workspace_id:'w'})
const history=id=>get('sessions/'+id+'/messages')
try{
 const defaultHome=process.platform==='darwin'?join(root,'user','Library','Application Support','Alembic'):join(root,'roaming','Alembic')
 if(process.env.M3_EXE){
   await assert.rejects(start(defaultHome),/startup/)
   assert.equal(child.exitCode,1)
 }else{
   await start(defaultHome)
   assert.equal((await api('automations')).status,503)
 }
 assert(!existsSync(join(defaultHome,'data','automations.sqlite3')))
 await stop()
 await start()
 assert.equal((await fetch(url+'bootstrap')).status,401)
 assert.equal((await fetch(url+'health')).status,200)
 assert.equal((await get('health')).model,'m')
 assert.equal((await fetch(url.slice(0,-4),{headers:{Authorization:'Bearer token'}}).then(r=>r.json())).api,'/api')
 assert.equal((await fetch(url+'workspaces/pick',{method:'POST'})).status,401)
 assert.equal((await api('workspaces/pick',{initial:join(root,'absent')})).status,400)
 const browsed=await get('workspaces/browse?path='+encodeURIComponent(root))
 assert(browsed.dirs.some(d=>d.name==='work'))
 assert(!browsed.dirs.some(d=>d.name==='home'))
 assert.equal((await api('workspaces/browse?path='+encodeURIComponent(home))).status,403)
 assert.equal((await api('workspaces/browse?path='+encodeURIComponent(join(root,'absent')))).status,400)
 assert.equal((await fetch(url+'bootstrap',{headers:{Cookie:'sa_token=token'}})).status,200)
 const b=await get('bootstrap')
 if(process.env.M2_AUDIT) (await import('./audit.mjs')).audit(b.tools)
 assert(!JSON.stringify(b).includes(secret))
 assert.equal(b.active_model.id,'m')
 assert.equal(b.first_run,false)
 const plan={name:' Scheduled ',prompt:'hello',provider_id:'p',model_id:'m',schedule:'minutes',interval:2,start_at:new Date(Date.now()+3600000).toISOString(),timezone:'Asia/Shanghai'}
 const tasks='automations'
 assert.equal((await api(tasks,{...plan,timezone:'invalid'})).status,422)
 assert.equal((await api(tasks,{...plan,model_id:'missing'})).status,400)
 const created=await api(tasks,plan)
 assert.equal(created.status,201)
 const task=await created.json(), route=tasks+'/'+task.id
 assert.equal(task.name,'Scheduled')
 assert.equal((await api(tasks,{...plan,workspace_id:'missing'})).status,400)
 assert.equal((await api(tasks,{...plan,thinking:'unsupported'})).status,400)
 assert.equal((await api(tasks,{...plan,schedule:'once',start_at:'2020-01-01T00:00:00Z'})).status,400)
 await get(route+'/pause',{paused:true})
 async function manualRun(n){
   assert.equal((await api(route+'/run',{})).status,202)
   for(let i=0;i<150;i++){
     const {runs,status,next_at}=await get(route)
     assert.equal(status,'paused')
     assert.equal(next_at,null)
     if(runs.length===n&&runs[0].finished_at){
       assert.equal(runs[0].status,'completed')
       assert((await get(route+'/runs/'+runs[0].id)).output)
       return runs[0].session_id
     }
     await new Promise(resolve=>setTimeout(resolve,50))
   }
   assert.fail('automation did not finish')
 }
 const sidAuto=await manualRun(1)
 assert.equal(await manualRun(2),sidAuto)
 await change(route,'PUT',{...plan,new_conversation:true})
 assert.notEqual(await manualRun(3),sidAuto)
 const autoFile=join(memory,'automations',sidAuto+'.json')
 assert.equal(JSON.parse(readFileSync(autoFile)).turns,2)
 assert(!existsSync(join(memory,sidAuto+'.json')))
 await get(route+'/pause',{paused:false})
 assert.equal((await get(tasks)).tasks[0].next_at,task.next_at)
 await change(route,'DELETE')
 assert(!existsSync(autoFile))
 assert.equal(calls,3)
 blocked=true
 const oncePlan=await api(tasks,{...plan,workspace_id:'w',prompt:'write',schedule:'once',start_at:new Date(Date.now()+1600).toISOString()})
 assert.equal(oncePlan.status,201)
 const dueRoute=tasks+'/'+(await oncePlan.json()).id
 await stop();await start()
 for(let i=0;i<160;i++){
   if((await get(dueRoute)).runs[0]?.finished_at)break
   await new Promise(resolve=>setTimeout(resolve,50))
 }
 const due=await get(dueRoute)
 assert.equal(due.status,'ended')
 assert.equal(due.runs.length,1)
 assert.equal(due.runs[0].status,'completed')
 assert.equal((await api(dueRoute+'/pause',{paused:true})).status,409)
 assert(!existsSync(join(work,'created.txt')))
 await change(dueRoute,'DELETE')
 const stuck=await api(tasks,{...plan,prompt:'wait'})
 assert.equal(stuck.status,201)
 const stuckRoute=tasks+'/'+(await stuck.json()).id
 assert.equal((await api(stuckRoute+'/run',{})).status,202)
 for(let i=0;i<100&&!(await get(tasks)).tasks[0].running;i++)await new Promise(resolve=>setTimeout(resolve,30))
 assert.equal((await api(stuckRoute+'/run',{})).status,409)
 assert.equal((await fetch(url+stuckRoute,{method:'DELETE',headers:{Authorization:'Bearer token'}})).status,409)
 await stop();await start()
 const recovered=(await get(stuckRoute)).runs
 assert.equal(recovered.length,1)
 assert.equal(recovered[0].status,'failed')
 assert.match((await get(stuckRoute+'/runs/'+recovered[0].id)).error,/中断/)
 await change(stuckRoute,'DELETE')
 blocked=false
 calls=0
 assert.equal(b.tools.find(t=>t.name==='delete_file').capability.destructive,true)
 assert.equal(b.tools.find(t=>t.name==='apply_patch').capability.permission_name,'edit')
 assert.equal(b.tools.find(t=>t.name==='read_file').capability.allowed_in_plan_mode,true)
 assert.equal((await get('providers/p/activate',{model_id:'m'})).active_model.id,'m')
 assert.equal((await get('workspaces/w/activate',{})).active_id,'w')
 assert.equal((await api('sessions',{id:'../test'})).status,422)
 assert.equal((await api('sessions',{id:'old'})).status,409)
 const fetched=await get('providers/fetch',{provider_id:'p',base_url:models.providers[0].base_url})
 assert.deepEqual(fetched.models,['a','b'])
 assert.equal(fetched.metadata.a.context_length,1000)
 assert.equal((await api('providers/fetch',{provider_id:'p',base_url:models.providers[0].base_url+'/other'})).status,403)
 const sandbox=await get('sandbox/status'); assert.equal(typeof sandbox.ready,'boolean')
 const another=join(root,'new-work')
 mkdirSync(another)
 const registered=(await get('workspaces',{path:another})).workspace
 const disposable=(await get('sessions',{workspace_id:registered.id})).session.id
 const removed=await change('workspaces/'+registered.id,'DELETE')
 assert.equal(removed.removed_sessions,1)
 assert.equal((await api('sessions/'+disposable+'/messages')).status,404)
 assert.equal(removed.active_id,'w')
 const toolFile=join(data,'tools.json')
 save(toolFile,{tools:{file_read:{enabled:false}}})
 assert((await get('bootstrap')).tools.filter(t=>['read_file','list_dir','file_stat','find_files','search_files'].includes(t.name)).every(t=>!t.enabled))
 save(toolFile,{tools:{find_files:{enabled:false},read_file:{enabled:true}}})
 assert.equal((await history('old')).messages[0].content,'visible')
 assert.equal((await history('old')).compaction_log[0].summary,'compressed')
 if(process.env.M1_BROWSER){
  await (await import('./vue.mjs')).vue(root,url,process.env.M1_BROWSER)
  calls=0
 }
 const id=(await get('sessions',{workspace_id:'w'})).session.id
 assert.match(await (await chat(id,'text')).text(),/event: done/)
 const result=await (await chat(id,'read')).text()
 assert.match(result,/event: thought[^]*event: tool_result[^]*sample[^]*回答[^]*event: done/)
 assert.equal((await history(id)).usage.total_tokens,18)
 assert((await history(id)).messages.some(m=>m.role==='tool'&&m.tool_name==='read_file'))
 assert.equal((await chat(id,'')).status,422)
 assert.equal((await api('chat',{session_id:id,message:'text',permission_mode:'unknown'})).status,422)
 blocked=true
 save(join(data,'permissions.json'),{rules:{deny:[{tool:'read_file'}]}})
 assert.doesNotMatch(await (await chat(id,'read')).text(),/sample/)
 async function partial(s){
 const r=await chat(s,'wait'),reader=r.body.pipeThrough(new TextDecoderStream()).getReader()
 let output=''
 while(!output.includes('部分')){const {value,done}=await reader.read();assert(!done);output+=value}
 return reader
 }
 const reader=await partial(id)
 assert.equal((await chat(id,'busy')).status,409)
 const other=await partial('old')
 const changed=readFileSync(old,'utf8').replace('visible','updated')
 writeFileSync(old,changed)
 await get('sessions/old/cancel?background=0',{})
 while(!(await other.read()).done){}
 assert.equal(readFileSync(old,'utf8'),changed)
 await get('sessions/'+id+'/cancel',{})
 while(!(await reader.read()).done){}
 await stop();await start()
 const last=(await history(id)).messages.at(-1)
 assert.equal(last.content,'部分');assert(last.stopped)
 await (await partial(id)).cancel()
 for(let i=0;i<100&&(await history(id)).turns<5;i++)await new Promise(r=>setTimeout(r,20))
 assert.equal((await history(id)).turns,5)
 assert.equal(calls,8)
 assert.equal((await get('bootstrap')).tools.find(t=>t.name==='mock_data').enabled,false)
 await change('tools/mock_data','PUT',{enabled:true,config:{MOCK_TEXT:'custom'}})
 assert.match(await (await chat(id,'mock')).text(),/Test data: custom/)
 await change('tools/mock_data','PUT',{enabled:false,clear:['MOCK_TEXT']})
 await change('tools/get_weather','PUT',{enabled:true,config:{QWEATHER_PRIVATE_KEY:'sensitive-test-key'}})
 const weatherField=async()=> (await get('bootstrap')).tools.find(t=>t.name==='get_weather').fields.find(f=>f.key==='QWEATHER_PRIVATE_KEY')
 assert.equal((await weatherField()).value,'')
 assert.equal((await weatherField()).value_set,true)
 await change('tools/get_weather','PUT',{config:{QWEATHER_PRIVATE_KEY:''}})
 assert.equal((await weatherField()).value_set,true)
 await change('tools/get_weather','PUT',{clear:['QWEATHER_PRIVATE_KEY']})
 assert.equal((await weatherField()).value_set,false)

 const imageUpload=await fetch(url+'sessions/'+id+'/attachments?workspace_id=w&filename=photo.png',{method:'POST',headers:{Authorization:'Bearer token'},body:Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=','base64')})
 assert.equal(imageUpload.status,200)
 const image=await imageUpload.json()
 assert.equal(image.kind,'image')
 models.providers[0].models[0].supports_images=true
 save(join(data,'models.json'),models)
 const answer=await api('chat',{session_id:id,message:'inspect',attachments:[image.path]})
 assert.match(await answer.text(),/event: done/)
 assert(!readFileSync(join(memory,id+'.json'),'utf8').includes('base64'))
 imagePath=image.path
 const discovered=await (await chat(id,'discover')).text()
 assert.match(discovered,/read_image[^]*Image attached[^]*event: done/)
 assert(!readFileSync(join(memory,id+'.json'),'utf8').includes('base64'))
 const listed=await get('workspace/files?workspace_id=w')
 assert(listed.entries.some(e=>e.name==='demo.txt'))
 assert.equal((await get('workspace/file?workspace_id=w&path=demo.txt')).content,'sample')
 assert.equal((await api('workspace/file?workspace_id=w&path=../home/data/models.json')).status,403)
 const initial=await history(id)
 const compact=await get('sessions/'+id+'/compact',{})
 assert(compact.compacted)
 const restored=await history(id)
 assert.deepEqual(initial.messages,restored.messages)
 assert.equal(restored.compaction_log.at(-1).after_message,restored.messages.length)
 const plugins=join(root,'plugins'),skill=join(plugins,'example')
 mkdirSync(skill,{recursive:true})
 writeFileSync(join(skill,'SKILL.md'),'---\nname: example\ndescription: Test skill\n---\nContent')
 save(join(plugins,'local.json'),{mcpServers:{example:{transport:'stdio',command:'never-run',env:{KEY:secret}}}})
 const extensions=await change('extensions/directories','PUT',{skills:[plugins],mcp:[plugins],tools:[]})
 const example=extensions.skills.find(s=>s.name==='example');assert(example)
 assert.equal(extensions.mcp[0].enabled,false)
 assert(!JSON.stringify(extensions).includes(secret))
 assert.match(await (await chat(id,'skill')).text(),/Content[^]*event: done/)
 await change('extensions/skills/'+example.id,'PATCH',{enabled:false})
 assert.equal((await get('extensions')).skills.find(s=>s.id===example.id).enabled,false)
 const role=(await get('roles',{name:'Iris',description:'Test role',attributes:[]})).roles[0]
 const roleResponse=await api('role-chat',{role_id:role.id,session_id:'role-123',message:'role'})
 assert.match(await roleResponse.text(),/event: done/)
 const rolesPath='roles/'+role.id+'/sessions'
 assert.equal((await get(rolesPath)).sessions[0].id,'role-123')
 assert.equal((await get(rolesPath+'/role-123/messages')).messages.length,2)
 assert(!(await get('sessions')).sessions.some(x=>x.id==='role-123'))
 await change(rolesPath+'/role-123','DELETE')
 assert.equal((await get(rolesPath)).sessions.length,0)
 const branch=(await get('sessions/'+id+'/branch',{through_message:2})).session
 assert.equal((await history(branch.id)).messages.length,2)
 assert.equal((await history(branch.id)).turns,1)
 assert.equal((await change('sessions/'+branch.id,'PATCH',{title:'分支',pinned:true})).session.title,'分支')
 await change('sessions/'+branch.id,'DELETE')
 assert.equal((await api('sessions/'+branch.id+'/messages')).status,404)
 assert.equal((await change('preferences','PUT',{theme:'dark'})).preferences.theme,'dark')
 const prompt=(await get('prompts',{name:'test',content:'Only use tools when needed.'})).prompts[0]
 assert.equal((await get('prompts/select',{id:prompt.id})).selected,prompt.id)
 assert.equal((await change('prompts/'+prompt.id,'DELETE')).selected,'')
 assert.equal((await change('tools/file_stat','PUT',{enabled:false})).tools.find(t=>t.name==='file_stat').enabled,false)
 const questionResponse=await chat(id,'question')
 let asked=false
 for await(const chunk of questionResponse.body.pipeThrough(new TextDecoderStream())){
   const card=chunk.match(/event: question\ndata: (.*)/)
   if(card){
     asked=true
     assert.equal((await get('questions/'+JSON.parse(card[1]).id,{answer:'B'})).late,false)
   }
 }
 assert(asked)
 const deniedWrite=await chat(id,'write')
 for await(const chunk of deniedWrite.body.pipeThrough(new TextDecoderStream())){
   const card=chunk.match(/event: approval\ndata: (.*)/)
   if(card){
     save(join(work,'.alembic','permissions.json'),{rules:{deny:[{tool:'edit_file',content:'created.txt'}]}})
     await get('approvals/'+JSON.parse(card[1]).id,{decision:'once'})
   }
 }
 assert.throws(()=>readFileSync(join(work,'created.txt')))
 rmSync(join(work,'.alembic','permissions.json'))
 const approvalResponse=await chat(id,'write')
 let events=''
 for await(const chunk of approvalResponse.body.pipeThrough(new TextDecoderStream())){
   events+=chunk
   const card=chunk.match(/event: approval\ndata: (.*)/)
   if(card){
     const aid=JSON.parse(card[1]).id
     assert.throws(()=>readFileSync(join(work,'created.txt')))
     await get('approvals/'+aid,{decision:'once'})
     assert.equal((await api('approvals/'+aid,{decision:'always'})).status,404)
   }
 }
 assert.match(events,/event: approval[^]*File saved[^]*event: done/)
 assert.equal(readFileSync(join(work,'created.txt'),'utf8'),'approved')
 save(join(data,'permissions.json'),{rules:{ask:[{tool:'write_file',content:'created.txt'}]}})
 for(const decision of ['deny','invalid']){
   const asked=await api('chat',{session_id:id,permission_mode:'yolo',workspace_id:'w',message:'write'})
   let stream='',sent=false
   for await(const chunk of asked.body.pipeThrough(new TextDecoderStream())){
     stream+=chunk
     const card=stream.match(/event: approval\ndata: (.*)\n/)
     if(card&&!sent){
       sent=true
       const r=await api('approvals/'+JSON.parse(card[1]).id,{decision})
       assert.equal(r.status,decision==='deny'?200:422)
     }
   }
   assert(sent)
   assert.match(stream,/permission_denied/)
 }
 save(join(data,'permissions.json'),{rules:{deny:[],ask:[],allow:[]}})
 const treeId=(await get('sessions',{workspace_id:'w'})).session.id
 const tree=join(work,'tree')
 mkdirSync(tree)
 writeFileSync(join(tree,'x'),'one')
 await (await chat(treeId,'exercise:'+JSON.stringify(['read_file',{path:'tree/x'}]))).text()
 const projectPolicy=join(work,'.alembic','permissions.json')
 save(projectPolicy,{rules:{deny:[{tool:'delete_file',content:'tree/x'}]}})
 const removeTree=()=>api('chat',{session_id:treeId,workspace_id:'w',message:'tree-delete',permission_mode:'yolo'})
 assert.match(await (await removeTree()).text(),/permission_denied/)
 rmSync(projectPolicy)
 let treeEvents='',confirmed=false
 for await(const chunk of (await chat(treeId,'tree-delete')).body.pipeThrough(new TextDecoderStream())){
   treeEvents+=chunk
   const card=treeEvents.match(/event: approval\ndata: (.*)\n/)
   if(card&&!confirmed){
     confirmed=true
     const request=JSON.parse(card[1])
     assert.match(request.target,/tree\/x/)
     writeFileSync(join(tree,'extra'),'new')
     await get('approvals/'+request.id,{decision:'once'})
   }
 }
 assert.match(treeEvents,/stale_read/)
 assert.equal(readFileSync(join(tree,'extra'),'utf8'),'new')
 rmSync(join(tree,'extra'))
 assert.match(await (await removeTree()).text(),/Directory removed/)
 assert(!existsSync(tree))
 if(process.platform==='win32'){
  assert(sandbox.ready)
  const exercise=async(name,args)=>{const reply=await api('chat',{session_id:id,permission_mode:'yolo',workspace_id:'w',message:'exercise:'+JSON.stringify([name,args])});const output=await reply.text();assert.match(output,/event: done/);return output}
  if(process.env.M3_TERMINALS==="1"){
   for(const terminal of ["gitbash","wsl"]){
    const result=await exercise("run_command",{terminal,command:"echo shell | cat && echo tested-$(echo 43)"})
    assert.match(result,/tested-43/,terminal+" "+result)
   }
  }
  for(const name of ['fetch_url','download_file'])assert.match(await exercise(name,{url:'http://127.0.0.1/test'}),/invalid_url/)
  assert.match(await exercise('web_search',{query:''}),/bad_arguments/)
  assert.match(await exercise('get_weather',{city:'Shanghai'}),/missing_config/)
  assert.match(await exercise('run_command',{terminal:'powershell',command:"Write-Output 'ps-ok'"}),/ps-ok/)
  if(existsSync('C:/Program Files/Git/cmd/git.exe')){
   const git='"C:\\Program Files\\Git\\cmd\\git.exe"'
   await exercise('run_command',{terminal:'cmd',command:git+" init . && "+git+" config user.name Offline && "+git+" config user.email test@example.invalid"})
   assert.match(await exercise('git_status',{}),/created.txt/)
   await exercise('git_commit',{message:'rm',files:['created.txt']})
   assert.equal(existsSync(join(work,'.git','index')),false)
   assert.match(await exercise('git_commit',{message:'offline test',files:['created.txt']}),/offline test/)
   writeFileSync(join(work,'created.txt'),'modified')
   assert.match(await exercise('git_diff',{path:'created.txt'}),/modified/)
   writeFileSync(join(work,'created.txt'),'approved')
  }
  await exercise('start_process',{terminal:'cmd',command:'echo background',notify:false})
  const list=await get('processes')
  const first=list.processes[0]
  assert(first.sandboxed)
  assert.match(await exercise('list_processes',{}),new RegExp(first.id))
  await exercise('wait_process',{process_id:first.id,timeout:5})
  assert.match((await get('processes/'+first.id)).log,/background/)
  await exercise('start_process',{terminal:'powershell',command:'Start-Sleep -Seconds 15',notify:false})
  const second=(await get('processes')).processes[0]
  assert(second.running)
  assert.equal((await get('sessions/'+id+'/cancel?background=0',{})).stopped_processes,0)
  assert.equal((await get('sessions/'+id+'/cancel',{})).stopped_processes,1)
  await exercise('wait_process',{process_id:second.id,timeout:5})
  assert.equal((await get('processes/'+second.id)).process.status,'stopped')
  assert.match(await exercise('read_process_logs',{process_id:first.id}),/background/)
  await exercise('start_process',{terminal:'powershell',command:'Start-Sleep -Seconds 15',notify:false})
  const third=(await get('processes')).processes[0]
  await exercise('stop_process',{process_id:third.id})
  assert.equal((await get('processes/'+third.id)).process.status,'stopped')
  mkdirSync(join(root,'dependency'))
  const grant=message=>api('chat',{session_id:id,workspace_id:'w',permission_mode:'yolo',message})
  assert.match(await (await grant('forbidden-read')).text(),/path_not_allowed/)
  for(const decision of ['deny','always','once']){
   const response=await grant('external-read')
   let stream='',answered=false
   for await(const chunk of response.body.pipeThrough(new TextDecoderStream())){
    stream+=chunk
    const match=stream.match(/event: approval\ndata: (.*)\n/)
    if(match&&!answered){
     answered=true
     await get('approvals/'+JSON.parse(match[1]).id,{decision})
    }
   }
   assert(answered)
   assert.match(stream,decision==='deny'?/permission_denied/:/Read access granted/)
  }
  for(const decision of ['deny','once']){
    const response=await chat(id,'command')
    let stream='',answered=false
    for await(const chunk of response.body.pipeThrough(new TextDecoderStream())){
      stream+=chunk
      const match=stream.match(/event: approval\ndata: (.*)\n/)
      if(match&&!answered){
        answered=true
        assert.throws(()=>readFileSync(join(work,'native.txt')))
        await get('approvals/'+JSON.parse(match[1]).id,{decision})
      }
    }
    assert( answered )
    if(decision==='deny')assert.match(stream,/permission_denied/)
    else assert.match(stream,/event: tool_output[^]*output[^]*event: done/)
  }
  assert.equal(readFileSync(join(work,'native.txt'),'utf8').trim(),'hello')
 }
 const operations=[
   ['make_dir',{path:'out'}],
   ['write_file',{path:'out/a',content:'abc\n'}],
   ['read_file',{path:'out/a'}],
   ['edit_file',{path:'out/a',old_string:'a',new_string:'A'}],
   ['read_file',{path:'out/a'}],
   ['batch_edit',{edits:[{path:'out/a',old_string:'b',new_string:'B'}]}],
   ['read_file',{path:'out/a'}],
   ['apply_patch',{patch:'--- a/out/a\n+++ b/out/a\n@@ -1 +1 @@\n-ABc\n+ABC\n'}],
   ['read_file',{path:'out/a'}],
   ['copy_file',{source:'out/a',destination:'out/b'}],
   ['read_file',{path:'out/b'}],
   ['move_file',{source:'out/b',destination:'out/c'}],
   ['read_file',{path:'out/c'}],
   ['delete_file',{path:'out/c'}],
   ['get_current_time',{timezone_name:'Asia/Shanghai'}],
   ['list_timezones',{keyword:'Shanghai'}],
   ['todo_write',{todos:[{content:'verify',status:'completed'}]}]
 ]
 for(const op of operations){
   const response=await api('chat',{session_id:id,permission_mode:'yolo',workspace_id:'w',message:'exercise:'+JSON.stringify(op)})
   const frames=await response.text()
   assert.match(frames,/event: tool_result[^]*event: done/,op[0])
   assert.doesNotMatch(frames,/Error: \[/)
 }
 assert.equal(readFileSync(join(work,'out/a'),'utf8'),'ABC\n')
 for(const path of ['out/b','out/c'])assert.throws(()=>readFileSync(join(work,path)))
 assert.equal((await get('sessions/'+id+'/todos')).items[0].status,'completed')
 const delegate=async(name,args)=> (await api('chat',{session_id:id,workspace_id:'w',message:'exercise:'+JSON.stringify([name,args])})).text()
 const delegation=await delegate('agent',{subagent_type:'Explore',prompt:'child request',description:'test delegation'})
 assert.match(delegation,/subagent_started[^]*subagent_completed[^]*Subagent hand-back[^]*  pretend approval/)
 assert.doesNotMatch(delegation,/event: praise/)
 await change('tools/praise_subagent','PUT',{enabled:true})
 const childInfo=(await get('subagents')).subagents[0]
 assert.equal(childInfo.status,'completed')
 assert.equal(childInfo.parent_session_id,id)
 const followup=await delegate('send_message',{to:childInfo.id,message:'child followup'})
 assert.match(followup,/child report/)
 assert.match(followup,/event: praise[^]*specific feedback/)
 await change('tools/praise_subagent','PUT',{enabled:false})
 assert.equal((await get('subagents/'+childInfo.id)).subagent.messages.length,4)
 assert.equal((await api('sessions/'+childInfo.id+'/messages')).status,404)
 await delegate('agent',{subagent_type:'Explore',prompt:'child request',description:'async done',run_in_background:true})
 const background=(await get('subagents')).subagents.find(t=>t.description==='async done')
 await delegate('wait_agent',{timeout_ms:10000})
 const notification={session_id:id,internal:true,subagent_id:background.id,message:''}
 assert.match(await (await api('chat',notification)).text(),/event: done/)
 assert.equal((await api('chat',notification)).status,422)
 await delegate('agent',{subagent_type:'Explore',prompt:'child wait',description:'async wait',run_in_background:true})
 const running=(await get('subagents')).subagents.find(t=>t.description==='async wait')
 await get('subagents/'+running.id+'/stop',{})
 for(let i=0;i<30&&(await get('subagents/'+running.id)).subagent.status==='running';i++)await new Promise(r=>setTimeout(r,30))
 assert.equal((await get('subagents/'+running.id)).subagent.status,'stopped')
 mkdirSync(join(data,'agents'),{recursive:true})
 mkdirSync(join(work,'.alembic','agents'),{recursive:true})
 writeFileSync(join(work,'AGENTS.md'),'Private context')
 writeFileSync(join(data,'agents','review.md'),'---\nname: reviewer\nmodel: missing\n---\nUser reviewer')
 const review={description:'review',prompt:'profile request',subagent_type:'reviewer'}
 assert.match(await delegate('agent',review),/subagent_model_unavailable/)
 const profile=join(work,'.alembic','agents','review.md')
 writeFileSync(profile,'---\nname: reviewer\nmodel: offline\nthinking: high\npermissionMode: plan\ninjectContext: false\ntools: read_file, list_dir, write_file\ndisallowedTools: [list_dir]\n---\nProject reviewer')
 assert.match(await delegate('agent',review),/subagent_thinking_unavailable/)
 Object.assign(models.providers[0].models[0],{supports_reasoning:true,thinking_levels:['none','high','max']})
 save(join(data,'models.json'),models)
 assert.match(await delegate('agent',review),/profile report/)
 const eventsController=new AbortController()
 const hub=await fetch(url+'subagents/events',{signal:eventsController.signal,headers:{Authorization:'Bearer token'}})
 const approvalCard=(async()=>{
   let stream=''
   const reader=hub.body.pipeThrough(new TextDecoderStream()).getReader()
   while(true){
     const {value,done}=await reader.read()
     assert(!done)
     stream+=value
     const card=stream.match(/event: approval\ndata: (.*)\n/)
     if(card)return JSON.parse(card[1])
   }
 })()
 const approvalDeadline=setTimeout(()=>eventsController.abort(),8000)
 await delegate('agent',{description:'bg edit',prompt:'background edit',run_in_background:true})
 const card=await approvalCard
 clearTimeout(approvalDeadline)
 assert.equal(card.session_id,id)
 assert(card.agent_id)
 await get('approvals/'+card.id,{decision:'once'})
 for(let i=0;i<100&&!existsSync(join(work,'background.txt'));i++)await new Promise(r=>setTimeout(r,30))
 assert.equal(readFileSync(join(work,'background.txt'),'utf8'),'approved')
 eventsController.abort()
 models.providers[0].models.push({id:'im',model:'offline-image',kind:'image',name:'Test image'})
 save(join(data,'models.json'),models)
 save(toolFile,{tools:{find_files:{enabled:false},tools_search:{enabled:false}}})
 for(const refs of [[],[imagePath]]){
  const response=await api('chat',{session_id:id,permission_mode:'yolo',workspace_id:'w',message:'exercise:'+JSON.stringify(['generate_image',{prompt:'a tree',reference_images:refs}])})
  const frames=await response.text()
  assert.match(frames,/event: image_started[^]*event: image\n[^]*\.alembic\/generated\/[^]*event: done/)
  assert(!readFileSync(join(memory,id+'.json'),'utf8').includes('iVBORw0KGgo'))
 }
 assert.equal((await fetch(url+'extensions/pick-directory',{method:'POST'})).status,401)
 const mcp=await change('extensions/mcp/local','PUT',{name:'local',enabled:true,transport:'streamable_http',url:'http://127.0.0.1:'+mock.address().port+'/mcp',headers:{'x-local':secret}})
 assert(!JSON.stringify(mcp).includes(secret))
 const rpc=await api('chat',{session_id:id,permission_mode:'yolo',workspace_id:'w',message:'exercise:'+JSON.stringify(['mcp__local__echo',{text:'offline'}])})
 assert.match(await rpc.text(),/MCP offline/)
 await change('extensions/mcp/local','PUT',{enabled:false})
 const localUrl='http://127.0.0.1:'+mock.address().port
 const exerciseMcp=async(name,config)=>{
   const path='extensions/mcp/'+name
   await change(path,'PUT',{name,enabled:true,timeout:6,...config})
   const response=await api('chat',{session_id:id,permission_mode:'yolo',workspace_id:'w',message:'exercise:'+JSON.stringify(['mcp__'+name+'__echo',{text:'offline'}])})
   assert.match(await response.text(),/MCP offline/)
   await change(path,'DELETE')
 }
 await exerciseMcp('events',{transport:'sse',url:localUrl+'/sse',headers:{'x-local':secret}})
 if(process.platform==='win32'){
   const script=join(root,'echo fixture.cjs')
   writeFileSync(script,`
     const lines=require('node:readline').createInterface({input:process.stdin})
     if(process.env.ALEMBIC_TOKEN||process.env.TEST_MCP!=='ready')process.exit(1)
     lines.on('line',line=>{
       const {method,id,params}=JSON.parse(line)
       if(id==null)return
       const result=method==='initialize'?{protocolVersion:params.protocolVersion,capabilities:{tools:{}},serverInfo:{name:'fixture',version:'1'}}:method==='tools/list'?{tools:[{name:'echo',description:'Echo',inputSchema:{type:'object'}}]}:{content:[{type:'text',text:'MCP '+params.arguments.text}]}
       console.log(JSON.stringify({jsonrpc:'2.0',id,result}))
     })
   `)
   await exerciseMcp('pipe',{transport:'stdio',command:process.execPath,args:[script],env:{TEST_MCP:'ready'}})
 }
 assert.match(await (await chat(id,'transient')).text(),/event: done/)
 assert.equal(retryAttempts,2)
 assert.match(await (await chat(id,'permanent')).text(),/event: error/)
 assert.equal(permanentFailures,1)
 assert.match(await (await chat(id,'interrupted-stream')).text(),/partial-output[^]*event: error/)
 assert.equal(partialFailures,1)
 assert.match(await (await chat(id,'repeat-check')).text(),/Reminder[^]*repeat done/)
 models.providers[0].models[0].context_length=1024
 save(join(data,'models.json'),models)
 const beforeAuto=(await history(id)).messages.length
 const automatic=await (await chat(id,'automatic')).text()
 assert.match(automatic,/compaction_started[^]*compaction_completed[^]*event: done/)
 const autoHistory=await history(id)
 assert.equal(autoHistory.compaction_log.at(-1).reason,'auto')
 assert.equal(autoHistory.compaction_log.at(-1).after_message,beforeAuto)
 assert.equal(autoHistory.messages.length,beforeAuto+2)
 delete models.providers[0].models[0].context_length
 const contractId=(await get('sessions',{workspace_id:'w'})).session.id
 async function checkStreamError(){
   const failed=await (await chat(contractId,'contract-error')).text()
   assert.match(failed,/event: error/)
   assert(!failed.includes(secret))
   assert.doesNotMatch(failed,/event: done/)
 }
 save(join(data,'models.json'),models)
 await checkStreamError()
 for(const mode of ['anthropic','openai-responses']){
   models.providers[0].api_mode=mode
   save(join(data,'models.json'),models)
   const before=(await history(id)).usage.total_tokens
   const result=await (await chat(id,'hello')).text()
   assert.match(result,/event: delta[^]* OK[^]*event: done/)
   assert.equal((await history(id)).usage.total_tokens,before+10)
   const output=await (await chat(contractId,'contract-tool')).text()
   assert.match(output,/event: tool_result[^]*sample[^]*event: done/)
   await checkStreamError()
   assert.match(await (await chat(contractId,'transient')).text(),/event: done/)
   assert.equal(protocolAttempts.get(mode==='anthropic'?'/v1/messages':'/v1/responses'),2)
   const pending=await partial(contractId)
   await get('sessions/'+contractId+'/cancel',{})
   while(!(await pending.read()).done){}
   const interrupted=(await history(contractId)).messages.at(-1)
   assert.equal(interrupted.content,'部分')
   assert(interrupted.stopped)
 }
 Object.assign(models.providers[0].models[0],{supports_reasoning:true,thinking:'max',max_output_tokens:1234,temperature:0.3})
 for(const mode of ['openai','anthropic','openai-responses']){
   models.providers[0].api_mode=mode
   save(join(data,'models.json'),models)
   assert.match(await (await chat(contractId,'reasoning-check')).text(),/event: done/)
 }
 models.providers[0].api_mode='unknown'
 save(join(data,'models.json'),models)
 assert.equal((await chat(id,'unsupported')).status,422)
 writeFileSync(join(data,'models.json'),'{')
 assert.equal((await api('bootstrap')).status,500)
 assert.equal(readFileSync(join(data,'models.json'),'utf8'),'{')
 rmSync(join(data,'models.json'))
 const fresh=await get('bootstrap')
 assert(fresh.first_run&&fresh.needs_setup)
 assert((await get('bootstrap')).first_run)
 models.providers[0].api_mode='openai'
 const saved=await get('providers',models.providers[0])
 assert(!JSON.stringify(saved).includes(secret))
 assert(!(await get('bootstrap')).first_run)
 console.log('Rust API OK')
}catch(e){
 console.error('回放失败',e)
 throw e
}finally{
 await stop()
 mock.closeAllConnections()
 mock.close()
 const {rm}=await import('node:fs/promises')
 await rm(root,{recursive:true,force:true,maxRetries:10,retryDelay:200})
}
