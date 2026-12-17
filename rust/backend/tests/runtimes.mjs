// Run on Windows after provisioning and verifying the locked runtime bundle.
import {spawn} from 'node:child_process'
import {createServer} from 'node:http'
import {once} from 'node:events'
import {cp,copyFile,readFile,writeFile,mkdir,mkdtemp,rm} from 'node:fs/promises'
import {join,resolve} from 'node:path'
import assert from 'node:assert/strict'
const target=resolve('rust/backend/target')
const root=await mkdtemp(join(target,'tmp','bundle-'))
const home=join(root,'home'),work=join(root,'work'),data=join(home,'data'),app=join(root,'app')
const exe=join(app,'alembic-backend.exe')
const bundle=join(app,'runtimes','win32-x64')
const lock=JSON.parse(await readFile('packaging/runtimes.lock.json','utf8'))
let backend
const mock=createServer(async(req,res)=>{
  let body=''
  for await(const buf of req)body+=buf
  const {messages}=JSON.parse(body)
  assert(messages[0].content.includes('# Workspace dependencies'))
  for(const {version} of Object.values(lock.artifacts))assert(messages[0].content.includes(version))
  const last=messages.at(-1)
  const delta=last.role==='tool'?{content:'completed'}:{tool_calls:[{
    id:'versions',index:0,function:{name:'run_command',arguments:JSON.stringify({terminal:'cmd',command:'python --version && node --version && pnpm --version'})}
  }]}
  res.writeHead(200,{'Content-Type':'text/event-stream'})
  res.end('data: '+JSON.stringify({choices:[{delta}]})+'\n\ndata: [DONE]\n\n')
})
try{
  for(const p of [app,data,work])await mkdir(p,{recursive:true})
  await copyFile(join(target,'debug','alembic-backend.exe'),exe)
  await cp('runtimes/win32-x64',bundle,{recursive:true})
  mock.listen(0,'127.0.0.1')
  await once(mock,'listening')
  await writeFile(join(data,'models.json'),JSON.stringify({active_provider_id:'p',active_model_id:'m',providers:[{id:'p',base_url:'http://127.0.0.1:'+mock.address().port+'/v1',models:[{id:'m',model:'fixture'}]}]}))
  await writeFile(join(data,'workspace.json'),JSON.stringify({active_id:'w',workspaces:[{id:'w',path:work,name:'test'}]}))
  const {SystemRoot,ComSpec,PROCESSOR_ARCHITECTURE,SystemDrive,PATHEXT}=process.env
  backend=spawn(exe,['--http'],{windowsHide:true,env:{PATH:'',SystemRoot,ComSpec,PATHEXT,WINDIR:SystemRoot,SystemDrive,PROCESSOR_ARCHITECTURE,USERPROFILE:home,APPDATA:join(root,'roaming'),LOCALAPPDATA:home,ALEMBIC_HOME:home,ALEMBIC_TOKEN:'test',WEB_PORT:'0'},stdio:['ignore','pipe','inherit']})
  const api=await Promise.race([once(backend.stdout,'data').then(([b])=>String(b).trim()+'/api/'),once(backend,'exit').then(()=>{throw Error('backend startup')})])
  const post=(path,v)=>fetch(api+path,{method:'POST',signal:AbortSignal.timeout(120000),headers:{Authorization:'Bearer test','Content-Type':'application/json'},body:JSON.stringify(v)})
  const {session}=await (await post('sessions',{workspace_id:'w'})).json()
  const result=await (await post('chat',{session_id:session.id,workspace_id:'w',permission_mode:'edit',message:'versions'})).text()
  assert.match(result,/event: done/)
  assert.doesNotMatch(result,/event: approval/)
  for(const {version} of Object.values(lock.artifacts))assert(result.includes(version),result)
  console.log('Bundled commands OK',Object.values(lock.artifacts).map(a=>a.version))
}finally{
  if(backend?.exitCode===null){const stopped=once(backend,'exit');backend.kill();await stopped}
  mock.closeAllConnections()
  mock.close()
  await rm(root,{recursive:true,force:true,maxRetries:8})
}
