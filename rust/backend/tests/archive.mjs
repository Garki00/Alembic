import assert from 'node:assert/strict'
import {readFileSync,existsSync,mkdtempSync,mkdirSync,writeFileSync,rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {createHash} from 'node:crypto'
import {verifyInstall,verifyArchive,safePath,prepareDev} from '../../../scripts/provision-runtimes.mjs'

const read=path=>readFileSync(path,'utf8')
const base='archive/python/'
const manifest=JSON.parse(read(base+'manifest.json'))
for(const [path,hash] of Object.entries(manifest.files)){
  assert.equal(createHash('sha256').update(readFileSync(base+path,'utf8').replaceAll('\r\n','\n')).digest('hex'),hash,path)
  if(path.endsWith('.py') || ['pyproject.toml','uv.lock','rust/Cargo.toml','packaging/backend.spec'].includes(path))assert(!existsSync(path),path)
}
assert(existsSync('extensions/builtin/skills/code-review/SKILL.md'))
for(const path of ['scripts/dev.ps1','scripts/reset-config.ps1','packaging/build.ps1','packaging/build-release.ps1','rust/backend/tests/acceptance.mjs','rust/backend/tests/audit.mjs']){
  assert.doesNotMatch(read(path),/\.venv|provision_runtimes\.py|from tools\.registry|web\/server\.py/)
}
for(const path of ['../bad','C:/bad','/bad','a\\..\\bad','x:stream'])assert.throws(()=>safePath(path))
assert.throws(()=>verifyArchive(Buffer.from('bad'),{sha256:'0'.repeat(64)}))
assert.throws(()=>verifyInstall('runtimes/win32-x64',{}))
assert.equal(Object.keys(manifest.files).filter(p=>p.endsWith('.py')).length,191)
const temp=mkdtempSync(join(tmpdir(),'alembic-runtime-'))
try{
  const src=join(temp,'src'),dest=join(temp,'release'),lock={platform:'win32-x64'}
  const files={}
  for(const name of ['node/node.exe','python/python.exe','pnpm/pnpm.exe','bin/pnpm.cmd']){
    mkdirSync(join(src,name.split('/')[0]),{recursive:true})
    writeFileSync(join(src,name),name)
    files[name]=createHash('sha256').update(name).digest('hex')
  }
  writeFileSync(join(src,'installed.json'),JSON.stringify({lock,files}))
  writeFileSync(join(src,'extra.exe'),'unlisted')
  prepareDev(src,dest,lock)
  const bundle=join(dest,'runtimes',lock.platform)
  verifyInstall(bundle,lock)
  assert(!existsSync(join(bundle,'extra.exe')))
  writeFileSync(join(bundle,'python/python.exe'),'broken')
  assert.throws(()=>prepareDev(src,dest,lock))
  assert.throws(()=>prepareDev(join(temp,'missing'),dest,lock))
}finally{rmSync(temp,{recursive:true,force:true})}
console.log('归档完整性与运行库拒绝路径验证通过',Object.keys(manifest.files).length)
