// Offline sidecar + Electron reverse proxy contract. Run from repository root.
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {once} from 'node:events'
import {cpSync,mkdtempSync,mkdirSync,writeFileSync,readFileSync,rmSync} from 'node:fs'
import {join,resolve} from 'node:path'
import {randomBytes} from 'node:crypto'
import {tmpdir} from 'node:os'
import {startFrontendServer} from '../../../desktop/frontend-server.js'
import {portFromLine,desktopHome,launch} from '../../../desktop/sidecar.js'

for(const invalid of ['http://localhost:8000','http://127.0.0.1:0','http://127.0.0.1:65536','http://127.0.0.1:1/a','https://example.org'])assert.throws(()=>portFromLine(invalid))
const root=mkdtempSync(join(tmpdir(),'alembic-m3-'))
const env={PATH:'',SystemRoot:process.env.SystemRoot,APPDATA:root,LOCALAPPDATA:root,USERPROFILE:root,TEMP:root,TMP:root}
const home=desktopHome(env)
const old=join(root,'Alembic')
assert.throws(()=>desktopHome({...env,ALEMBIC_HOME:old}))
const exe=resolve(process.argv[2]||'dist/alembic-rust/alembic-backend.exe')
const previous=process.env.M3_PREVIOUS_EXE && resolve(process.env.M3_PREVIOUS_EXE)
const backup=join(root,'rollback')
let child,proxy
try{
  mkdirSync(join(old,'data'),{recursive:true})
  const prefs='{"theme":"dark"}'
  writeFileSync(join(old,'data/preferences.json'),prefs)
  execFileSync(previous||exe,['--import',old],{env:{...env,ALEMBIC_HOME:home},windowsHide:true})
  if(process.env.M1_BROWSER){
    const ui=launch(exe,{...env,ALEMBIC_HOME:join(root,'first-run')},'token','inherit',15000)
    child=ui.child
    const port=await ui.ready
    const api='http://127.0.0.1:'+port+'/api/'
    await (await import('./vue.mjs')).vue(root,api,process.env.M1_BROWSER,true)
    const state=await (await fetch(api+'bootstrap',{headers:{Authorization:'Bearer token'}})).json()
    assert.equal(state.first_run,false)
    assert.equal(state.active_model.model,'deepseek-chat')
    const exit=once(child,'exit')
    child.stdin.end()
    await exit
  }
  // 在已保存配置后终止测试进程，验证新进程能读取已落盘的数据和原始导入副本。
  for(let i=0;i<(previous?4:3);i++){
    const token=randomBytes(24).toString('hex')
    const start=performance.now()
    const program=previous && (i===0||i===3)?previous:exe
    const launched=launch(program,i===3?{...env,ALEMBIC_HOME:backup}:env,token,'inherit',15000)
    child=launched.child
    const exited=once(child,'exit')
    const port=await launched.ready
    const base='http://127.0.0.1:'+port
    assert.equal((await fetch(base+'/api/health')).status,200)
    console.log('启动至健康检查 ms',Math.round(performance.now()-start))
    proxy=await startFrontendServer({root:resolve('frontend/dist'),backendPort:port,token,log:()=>{}})
    const url='http://127.0.0.1:'+proxy.port
    assert.equal((await fetch(url+'/api/bootstrap')).status,401)
    const page=await fetch(url+'/?token='+token)
    const cookie=page.headers.get('set-cookie')
    assert.match(cookie,/HttpOnly/i)
    const headers={cookie:cookie.split(';')[0]}
    const b=await (await fetch(url+'/api/bootstrap',{headers})).json()
    assert.equal(b.preferences.theme,'dark')
    if(i===0){
      assert(b.first_run)
      const save=(path,body,method='POST')=>fetch(url+'/api/'+path,{
        headers:{...headers,'Content-Type':'application/json'},method,body:JSON.stringify(body)
      })
      const provider={id:null,provider:'deepseek',name:'',base_url:'https://example.invalid/v1',
        api_mode:'',api_key:'offline-fixture',models:[{id:null,model:'deepseek-chat',name:'',kind:'chat'}]}
      for(const invalid of [{api_key:''},{api_mode:'unknown'},{models:[]},{name:42}]){
        assert.equal((await save('providers',{...provider,...invalid})).status,422)
      }
      const result=await save('providers',provider)
      assert.equal(result.status,200)
      const saved=await result.json()
      assert.equal(saved.provider.name,'')
      assert.equal(saved.active_model.model,'deepseek-chat')
      assert(!JSON.stringify(saved).includes(provider.api_key))
      const prefs={transcript_view:'standard',collapse_timing:'completion',terminal:'powershell'}
      assert.equal((await save('preferences',prefs,'PUT')).status,200)
    }else{
      assert.equal(b.first_run,false)
      assert.equal(b.needs_setup,false)
      assert.equal(b.active_model.model,'deepseek-chat')
    }
    if(process.platform==='win32'){
      const stats=JSON.parse(execFileSync('powershell.exe',['-NoProfile','-Command',
        `$p=Get-Process -Id ${child.pid}; @{bytes=$p.WorkingSet64;modules=@($p.Modules.ModuleName)} | ConvertTo-Json -Compress`],
        {encoding:'utf8',windowsHide:true}))
      assert(!stats.modules.some(m=>/^(python.*|alembic_core)\.dll$/i.test(m)))
      console.log('后端工作集 MiB',(stats.bytes/1048576).toFixed(1))
    }
    const controller=new AbortController()
    const events=await fetch(url+'/api/processes/events',{headers,signal:controller.signal})
    assert.match(events.headers.get('content-type'),/text\/event-stream/)
    controller.abort()
    await proxy.close()
    proxy=null
    if(i===1){
      assert(child.kill('SIGKILL'))
      const [code,signal]=await exited
      assert(signal==='SIGKILL'||(code!==null && code!==0))
      assert.equal(readFileSync(join(old,'data/preferences.json'),'utf8'),prefs)
      continue
    }
    child.stdin.end()
    const deadline=setTimeout(()=>child.kill(),5000)
    assert.equal((await exited)[0],0)
    if(previous && i===0)cpSync(home,backup,{recursive:true,errorOnExist:true,force:false})
    clearTimeout(deadline)
    assert.equal(readFileSync(join(old,'data/preferences.json'),'utf8'),prefs)
  }
  console.log('桌面后端重启、代理鉴权、事件断流与旧数据保留通过')
  if(previous)console.log('旧后端创建数据、新后端读取与重启、旧后端使用升级前副本回退通过')
}finally{
  if(proxy)await proxy.close()
  if(child?.exitCode===null)child.kill()
  rmSync(root,{recursive:true,force:true,maxRetries:10})
}
