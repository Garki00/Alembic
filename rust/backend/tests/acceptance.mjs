// Windows offline acceptance. Run from the repository root after the frontend build.
import {execFileSync} from 'node:child_process'
import {accessSync} from 'node:fs'
import assert from 'node:assert/strict'

assert.equal(process.platform,'win32')
const browser=process.env.M1_BROWSER || 'C:/Program Files/Google/Chrome/Application/chrome.exe'
for(const path of [browser,'C:/Program Files/Git/cmd/git.exe','frontend/dist/index.html'])accessSync(path)
const run=(command,args,env=process.env)=>execFileSync(command,args,{stdio:'inherit',env})
run(process.execPath,['scripts/provision-runtimes.mjs','--offline','--verify'])
run(process.execPath,['rust/backend/tests/archive.mjs'])
const flags=['--manifest-path','rust/backend/Cargo.toml','--locked','--offline']
run('cargo',['test',...flags])
run('cargo',['test',...flags,'--test','commands','--test','windows_sandbox','--','--ignored'])
run(process.execPath,['rust/backend/tests/chat.mjs'],{...process.env,M1_BROWSER:browser,M2_AUDIT:'1'})
run(process.execPath,['rust/backend/tests/runtimes.mjs'])
if(process.argv.includes('--pickers'))run(process.execPath,['rust/backend/tests/picker.mjs'])
console.log('M2 自动验收通过')
