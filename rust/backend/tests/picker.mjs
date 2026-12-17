// Interactive Windows integration. Select the initial temporary workspace, then cancel the extension picker.
import {spawn} from 'node:child_process'
import {once} from 'node:events'
import {mkdir,mkdtemp,rm} from 'node:fs/promises'
import {join,resolve} from 'node:path'
import assert from 'node:assert/strict'
const root=await mkdtemp(resolve('rust/backend/target/tmp/pick-'))
const work=join(root,'M2-workspace')
await mkdir(work)
const child=spawn(resolve('rust/backend/target/debug/alembic-backend.exe'),['--http'],{windowsHide:true,env:{SystemRoot:process.env.SystemRoot,APPDATA:process.env.APPDATA,USERPROFILE:process.env.USERPROFILE,PATH:'',WEB_PORT:'0',ALEMBIC_HOME:join(root,'home'),ALEMBIC_TOKEN:'picker-test'},stdio:['ignore','pipe','inherit']})
try{
 const url=String((await once(child.stdout,'data'))[0]).trim()
 async function pick(path){
   const response=await fetch(url+'/api/'+path,{method:'POST',headers:{Authorization:'Bearer picker-test','Content-Type':'application/json'},body:JSON.stringify({initial:work}),signal:AbortSignal.timeout(180000)})
   assert.equal(response.status,200)
   return response.json()
 }
 const chosen=await pick('workspaces/pick')
 assert.equal(chosen.cancelled,false)
 assert.equal(resolve(chosen.path),work)
 console.log('Workspace picker OK')
 assert.equal((await pick('extensions/pick-directory')).cancelled,true)
 console.log('Extension picker cancel OK')
}finally{
 if(child.exitCode===null){const done=once(child,'exit');child.kill();await done}
 await rm(root,{recursive:true,force:true,maxRetries:5})
}
