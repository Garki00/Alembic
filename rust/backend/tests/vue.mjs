import {spawn} from 'node:child_process'
import {createServer,request} from 'node:http'
import {once} from 'node:events'
import {readFileSync} from 'node:fs'
import {join,basename} from 'node:path'
import {setTimeout as sleep} from 'node:timers/promises'

// Runs in a temporary browser profile, against the existing production Vue bundle.
async function scenario(){
 const pause=ms=>new Promise(r=>setTimeout(r,ms))
 const wait=async check=>{
 for(let i=0;i<150;i++){if(check())return;await pause(100)}
 throw Error(String(check))
 }
 const input=()=>document.querySelector('#input')
 const text=()=>document.body.innerText
 const button=label=>Array.from(document.querySelectorAll('button')).find(b=>b.innerText.trim()===label)
 const send=async msg=>{
 await wait(()=>input()&&!input().disabled)
 input().value=msg
 input().dispatchEvent(new Event('input',{bubbles:true}))
 await pause(100)
 input().dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))
 }
 try{
 await wait(()=>input()&&!input().disabled)
 if(!sessionStorage.checked){
 document.querySelector('.new-chat-btn').click()
 await pause(250)
 await send('read')
 await wait(()=>text().includes('回答'))
 await send('wait')
 await wait(()=>text().includes('部分'))
 button('停止').click()
 await pause(700)
 const row=label=>Array.from(document.querySelectorAll('.session-title')).find(e=>e.innerText.trim()===label)
 await wait(()=>row('read')&&row('旧会话'))
 row('旧会话').click()
 await wait(()=>text().includes('visible')&&!text().includes('部分'))
 row('read').click()
 await wait(()=>text().includes('部分'))
 sessionStorage.checked='yes'
 location.reload()
 return
 }
 await wait(()=>text().includes('部分')&&text().includes('回答'))
 await fetch('/result',{method:'POST',body:'OK'})
 }catch(e){await fetch('/result',{method:'POST',body:String(e)+' '+text().slice(0,500)})}
}
async function onboarding(){
 const wait=async check=>{
   for(let i=0;i<120;i++){
     if(check())return
     await new Promise(resolve=>setTimeout(resolve,100))
   }
   throw Error(String(check))
 }
 const find=selector=>document.querySelector('.onboarding '+selector)
 const fill=(selector,value)=>{
   const field=find(selector)
   field.value=value
   field.dispatchEvent(new Event('input',{bubbles:true}))
 }
 try{
   await wait(()=>find('input[type=password]'))
   fill('input[type=password]','offline-fixture')
   find('.provider-models-actions button:last-child').click()
   await wait(()=>find('.provider-model-row input'))
   fill('.provider-model-row input','deepseek-chat')
   find('button.btn-primary').click()
   await wait(()=>find('button.btn-primary')?.innerText.trim()==='开始使用')
   find('button.btn-primary').click()
   await wait(()=>!document.querySelector('.onboarding'))
   await fetch('/result',{method:'POST',body:'OK'})
 }catch(e){await fetch('/result',{method:'POST',body:String(e)})}
}
export async function vue(root,api,exe,firstRun=false){
 let done
 const result=new Promise(r=>done=r)
 const server=createServer((req,res)=>{
 if(req.url==='/result'){let b='';req.on('data',c=>b+=c);req.on('end',()=>{res.end();done(b)});return}
 if(req.url.startsWith('/api/')){
 const upstream=request(new URL(req.url,api),{method:req.method,headers:req.headers},r=>{
 if(r.statusCode>=400)console.log(req.url,r.statusCode)
 res.writeHead(r.statusCode,r.headers);r.pipe(res)
 })
 upstream.on('error',()=>res.end());res.on('close',()=>upstream.destroy());req.pipe(upstream);return
 }
 if(req.url.startsWith('/?')||req.url==='/'){
 res.setHeader('content-type','text/html;charset=utf-8')
 res.end(readFileSync('frontend/dist/index.html','utf8')+'<script>('+(firstRun?onboarding:scenario).toString()+')()</script>');return
 }
 if(/^\/assets\/[\w.-]+\.(js|css)$/.test(req.url)){
 res.setHeader('content-type',req.url.endsWith('.js')?'application/javascript':'text/css')
 res.end(readFileSync(join('frontend/dist/assets',basename(req.url))));return
 }
 res.writeHead(404);res.end()
 })
 server.listen(0,'127.0.0.1');await once(server,'listening')
 const browser=spawn(exe,['--headless=new','--disable-gpu','--no-first-run','--disable-background-networking','--user-data-dir='+join(root,'profile'),'http://127.0.0.1:'+server.address().port+'/?token=token'],{windowsHide:true,stdio:'ignore'})
 try{
 const message=await Promise.race([result,sleep(40000,'timeout',{ref:false}),once(browser,'exit').then(()=> 'browser exited')])
 if(message!=='OK')throw Error(message)
 console.log('Vue OK')
 }finally{
   if(browser.exitCode===null&&browser.signalCode===null){
     const exited=once(browser,'exit')
     browser.kill()
     await Promise.race([exited,sleep(5000,undefined,{ref:false})])
   }
   server.closeAllConnections()
   server.close()
 }
}
