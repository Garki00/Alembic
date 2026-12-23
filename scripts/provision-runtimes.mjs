// Build-time only. Agent commands never install or download dependencies.
import {createHash, randomUUID} from 'node:crypto'
import {execFileSync} from 'node:child_process'
import {isDeepStrictEqual} from 'node:util'
import {fileURLToPath} from 'node:url'
import {dirname,join,resolve} from 'node:path'
import {copyFileSync,existsSync,lstatSync,mkdirSync,mkdtempSync,readFileSync,readdirSync,renameSync,rmSync,writeFileSync} from 'node:fs'

const project=fileURLToPath(new URL('../',import.meta.url))
const hash=bytes=>createHash('sha256').update(bytes).digest('hex')
export function safePath(name){
  const path=name.replaceAll('\\','/').replace(/\/$/,'')
  if(path.startsWith('/')||path.includes(':')||path.split('/').some(p=>!p||/[. ]$/.test(p)))
    throw Error('不安全的运行库路径 '+name)
  return path
}
export function verifyArchive(bytes,spec){
  if(hash(bytes)!==spec.sha256 || (spec.integrity && spec.integrity!=='sha512-'+createHash('sha512').update(bytes).digest('base64')))
    throw Error('运行库压缩包校验失败 '+spec.filename)
}
function regular(path,dir=false){
  const stat=lstatSync(path)
  if(dir?!stat.isDirectory():!stat.isFile())throw Error('拒绝链接或特殊文件 '+path)
}
function inventory(root,files,prefix=''){
  regular(root,true)
  for(const item of readdirSync(root,{withFileTypes:true})){
    const path=join(root,item.name),name=safePath(prefix+item.name)
    if(item.isDirectory())inventory(path,files,name+'/')
    else {regular(path);files[name]=hash(readFileSync(path))}
  }
}
export function verifyInstall(root,lock,stage){
  regular(root,true)
  const receipt=join(root,'installed.json')
  regular(receipt)
  const data=JSON.parse(readFileSync(receipt,'utf8'))
  if(!isDeepStrictEqual(data.lock,lock))throw Error('运行库与锁文件不匹配')
  for(const file of ['node/node.exe','python/python.exe','pnpm/pnpm.exe','bin/pnpm.cmd']){
    if(!Object.hasOwn(data.files,file))throw Error('清单缺少 '+file)
  }
  const checked=new Set()
  for(const [name,expected] of Object.entries(data.files)){
    const parts=safePath(name).split('/')
    if(parts.includes('__pycache__')||/\.py[co]$/.test(name))continue
    const leaf=parts.pop()
    let parent=root
    for(const part of parts){
      parent=join(parent,part)
      if(!checked.has(parent)){regular(parent,true);checked.add(parent)}
    }
    const file=join(parent,leaf)
    regular(file)
    if(hash(readFileSync(file))!==expected)throw Error('运行库文件校验失败 '+name)
    if(stage){
      // 仅复制已核验的清单文件，不把工作区的额外文件带进命令搜索路径。
      const output=join(stage,name)
      mkdirSync(dirname(output),{recursive:true})
      copyFileSync(file,output)
    }
  }
  if(stage)writeFileSync(join(stage,'installed.json'),JSON.stringify(data))
  return data
}
export function prepareDev(source,release,lock){
  const parent=join(release,'runtimes'),dest=join(parent,'win32-x64')
  mkdirSync(parent,{recursive:true})
  regular(parent,true)
  if(existsSync(dest)){
    const receipt=verifyInstall(dest,lock)
    if(!isDeepStrictEqual(receipt,verifyInstall(source,lock)))throw Error('开发运行库已过期，请清理开发构建目录后重试')
    return
  }
  const stage=mkdtempSync(join(parent,'.dev-'))
  try{
    verifyInstall(source,lock,stage)
    verifyInstall(stage,lock)
    renameSync(stage,dest)
  }finally{rmSync(stage,{recursive:true,force:true,maxRetries:3})}
}
export function provision(base,offline,verify){
  const lock=JSON.parse(readFileSync(join(base,'packaging/runtimes.lock.json'),'utf8'))
  if(lock.platform!=='win32-x64')throw Error('仅支持 Windows x64')
  const parent=join(base,'runtimes'),root=join(parent,lock.platform)
  if(existsSync(root)||verify){verifyInstall(root,lock);return}
  const cache=join(base,'.tmp/runtime-downloads')
  mkdirSync(cache,{recursive:true})
  mkdirSync(parent,{recursive:true})
  const stage=mkdtempSync(join(parent,'.provision-')),bundle=join(stage,'bundle')
  const system=join(process.env.SystemRoot,'System32')
  const tar=(...args)=>execFileSync(join(system,'tar.exe'),args,{encoding:'utf8',maxBuffer:32*1024*1024})
  try{
    mkdirSync(bundle)
    for(const key of ['python','node','pnpm']){
      const spec=lock.artifacts[key],archive=join(cache,safePath(spec.filename))
      if(!existsSync(archive)){
        if(offline)throw Error('离线缓存缺失 '+archive)
        const part=join(stage,randomUUID())
        execFileSync(join(system,'curl.exe'),['-q','--proto','=https','--proto-redir','=https','-fsSL','--max-time','300','-o',part,'--',spec.url])
        verifyArchive(readFileSync(part),spec)
        renameSync(part,archive)
      }
      regular(archive)
      verifyArchive(readFileSync(archive),spec)
      // 提取前检查每个成员，禁止目录穿越、符号链接和硬链接。
      for(const path of tar('-tf',archive).trimEnd().split(/\r?\n/))safePath(path)
      if(tar('-tvf',archive).trimEnd().split(/\r?\n/).some(line=>!/^[-d]/.test(line)))throw Error('压缩包包含链接或特殊文件')
      const unpack=join(stage,key)
      mkdirSync(unpack)
      tar('-xf',archive,'-C',unpack)
      renameSync(join(unpack,safePath(spec.directory)),join(bundle,key))
    }
    mkdirSync(join(bundle,'bin'))
    writeFileSync(join(bundle,'bin/pnpm.cmd'),'@echo off\r\nsetlocal\r\nset "PATH=%~dp0..\\node;%PATH%"\r\n"%~dp0..\\pnpm\\pnpm.exe" %*\r\nexit /b %errorlevel%\r\n')
    const files=Object.create(null)
    inventory(bundle,files)
    writeFileSync(join(bundle,'installed.json'),JSON.stringify({lock,files},null,2)+'\n')
    verifyInstall(bundle,lock)
    renameSync(bundle,root)
  }finally{rmSync(stage,{recursive:true,force:true,maxRetries:3})}
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  const flags=process.argv.slice(2)
  if(flags.length===1 && flags[0]==='--dev'){
    const lock=JSON.parse(readFileSync(join(project,'packaging/runtimes.lock.json'),'utf8'))
    prepareDev(join(project,'runtimes/win32-x64'),join(project,'rust/backend/target/release'),lock)
    console.log('开发运行库校验通过')
  }else{
    if(flags.some(f=>!['--offline','--verify'].includes(f)))throw Error('未知参数')
    provision(project,flags.includes('--offline'),flags.includes('--verify'))
    console.log('内置 Python、Node.js 和 pnpm 校验通过')
  }
}
