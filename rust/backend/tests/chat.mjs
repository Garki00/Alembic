// Offline API contract test. Run after cargo build.
import {spawn} from 'node:child_process'
import {createServer} from 'node:http'
import {once} from 'node:events'
import {mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync} from 'node:fs'
import {resolve,join} from 'node:path'

import assert from 'node:assert/strict'
const tmp=resolve('rust/backend/target/tmp')
mkdirSync(tmp,{recursive:true})
const root=mkdtempSync(join(tmp,'alembic-test-'))
const home=join(root,'home'), work=join(root,'work'), data=join(home,'data'), memory=join(home,'memory')
for(const d of [work,data,memory]) mkdirSync(d,{recursive:true})
const save=(file,obj)=>writeFileSync(file,JSON.stringify(obj))
const secret='secret-canary-123'
let calls=0,blocked=false,imagePath
const mock=createServer(async(req,res)=>{
 if(req.url==='/v1/models'){
   assert.equal(req.headers.authorization,'Bearer '+secret)
   res.end(JSON.stringify({data:[{id:'b'},{id:'a',context_length:1000},{id:'a'}]}))
   return
 }
 let body=''
 for await(const chunk of req)body+=chunk
 const {tools=[],messages}=JSON.parse(body)
 if(req.url==='/v1/messages'||req.url==='/v1/responses'){
   const anthropic=req.url.endsWith('messages')
   const payload=JSON.parse(body)
   assert.equal(anthropic?req.headers['x-api-key']:req.headers.authorization,anthropic?secret:'Bearer '+secret)
   assert(anthropic?payload.system:payload.input.length)
   const frames=anthropic?[
     {type:'message_start',message:{usage:{input_tokens:8}}},
     {type:'content_block_delta',index:0,delta:{type:'text_delta',text:'Messages OK'}},
     {type:'message_delta',usage:{output_tokens:2}},
     {type:'message_stop'}
   ]:[
     {type:'response.output_text.delta',delta:'Responses OK'},
     {type:'response.completed',response:{usage:{input_tokens:8,output_tokens:2}}}
   ]
   res.writeHead(200,{'content-type':'text/event-stream'})
   res.end(frames.map(x=>'data: '+JSON.stringify(x)+'\n\n').join(''))
   return
 }
 assert.equal(req.url,'/v1/chat/completions')
 assert.equal(req.headers.authorization,'Bearer '+secret)
 assert(!tools.some(t=>t.function.name==='find_files'))
 calls++
 res.writeHead(200,{'content-type':'text/event-stream'})
 const send=delta=>res.write('data: '+JSON.stringify({choices:[{delta}]})+'\r\n\r\n')
 const last=messages.at(-1)
 if(Array.isArray(last.content)){
   assert.match(last.content.at(-1).image_url.url,/^data:image\/png;base64,/)
 }
 if(last.content==='role'){
   assert(messages[0].content.includes('Iris'))
   assert.deepEqual(tools.map(t=>t.function.name).sort(),['get_current_time','list_timezones'])
 }
 if(last.content==='wait'){send({content:'部分'});return}
 if(typeof last.content==='string'&&last.content.startsWith('exercise:')){
   const [name,args]=JSON.parse(last.content.slice(9))
   assert(tools.some(t=>t.function.name===name))
   send({tool_calls:[{index:0,id:'exercise',function:{name,arguments:JSON.stringify(args)}}]})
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
    if(last.tool_call_id==='exercise')assert.doesNotMatch(last.content,/^Error:/)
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
async function start(){
 child=spawn(resolve('rust/backend/target/debug/alembic-backend'+(process.platform==='win32'?'.exe':'')),['--http'],{env:{PATH:'',ALEMBIC_HOME:home,ALEMBIC_TOKEN:'token',WEB_PORT:'0',SystemRoot:process.env.SystemRoot||''},stdio:['ignore','pipe','inherit']})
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
 await start()
 assert.equal((await fetch(url+'bootstrap')).status,401)
 assert.equal((await fetch(url+'health')).status,200)
 assert.equal((await fetch(url+'bootstrap',{headers:{Cookie:'sa_token=token'}})).status,200)
 const b=await get('bootstrap')
 assert(!JSON.stringify(b).includes(secret))
 assert.equal(b.active_model.id,'m')
 assert.equal(b.first_run,false)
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
 assert.equal((await get('sandbox/status')).ready,false)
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
 save(join(data,'permissions.json'),{rules:{deny:[],ask:[],allow:[]}})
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
 for(const mode of ['anthropic','openai-responses']){
   models.providers[0].api_mode=mode
   save(join(data,'models.json'),models)
   const before=(await history(id)).usage.total_tokens
   const result=await (await chat(id,'hello')).text()
   assert.match(result,/event: delta[^]* OK[^]*event: done/)
   assert.equal((await history(id)).usage.total_tokens,before+10)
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
}finally{await stop();mock.closeAllConnections();mock.close();rmSync(root,{recursive:true,force:true,maxRetries:5})}
