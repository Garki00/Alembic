// Run an isolated Electron smoke test with the packaged executable or local Electron.
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { tmpdir } from 'node:os'
import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'

const root = mkdtempSync(join(tmpdir(), 'alembic-electron-'))
const report = join(root, 'report.json')
const packaged = process.argv[2]
const exe = resolve(packaged || 'desktop/node_modules/electron/dist/electron.exe')
const entry = process.env.M3_SLOW_SPLASH ? 'rust/backend/tests/startup.cjs' : 'desktop'
const args = packaged ? ['--smoke'] : [resolve(entry), '--frozen', '--smoke']
const env = { ...process.env, ALEMBIC_USER_DATA: join(root, 'profile'),
  ALEMBIC_HOME: join(root,'home'), ALEMBIC_SMOKE_REPORT: report, ALEMBIC_LOG: join(root,'desktop.log') }
for(const key of ['ALEMBIC_BACKEND','ELECTRON_RUN_AS_NODE','ALEMBIC_FORCE_NO_SANDBOX'])delete env[key]
const child = spawn(exe,args,{env,windowsHide:true,stdio:'inherit'})
const timer = setTimeout(()=>child.kill(),65000)
try {
  const [code] = await once(child,'exit')
  assert.equal(code,0)
  const result = JSON.parse(readFileSync(report,'utf8'))
  assert(result.authenticated && result.tray && result.backendPid,JSON.stringify(result))
  const log=readFileSync(env.ALEMBIC_LOG,'utf8')
  const splash=log.indexOf('页面加载完成：启动页')
  assert(splash>=0 && splash<log.indexOf('页面加载完成：http://127.0.0.1'))
  assert.doesNotMatch(log,/显示错误页|启动失败|\?token=|data:text\/html/)
  for(let attempt=0;attempt<50;attempt++){
    try { process.kill(result.backendPid,0) } catch(error) {
      if(error.code!=='ESRCH')throw error
      console.log('Electron 鉴权、托盘创建、退出与后端回收通过')
      break
    }
    assert(attempt<49,'后端进程未退出')
    await sleep(100)
  }
} finally {
  clearTimeout(timer)
  rmSync(root,{recursive:true,force:true,maxRetries:10})
}
