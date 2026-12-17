import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import fs from 'node:fs'
const read=f=>fs.readFileSync(f,'utf8'),norm=p=>p.replace(/\{[^}]+\}/g,'{}')
const py=new Set(),rs=new Set()
for(const f of ['web/server.py','web/automations.py']){
for(const [,verb,path] of read(f).matchAll(/@(?:app|router)\.(get|post|put|delete|patch)\(\s*["']([^"']*)/g))py.add(verb+' '+norm((f.includes('automations')?'/api/automations':'')+path))
}
for(const f of ['http','settings_api','extensions','automations/mod']){
for(const [,path,methods] of read('rust/backend/src/'+f+'.rs').matchAll(/\.route\(\s*"([^"]+)"\s*,([\s\S]*?)(?=\n\s*\.(?:route\(|layer\(|with_state\(|merge\()|\n\})/g)){
 for(const [,verb] of methods.matchAll(/\b(get|post|put|delete|patch)\(/g))rs.add(verb+' '+norm(path))
}}
assert.deepEqual(rs,py)
assert(rs.size>=77)
const paths=new Set([...rs].map(pair=>pair.split(' ')[1]))
const vue=new Set()
for(const file of fs.readdirSync('frontend/src',{recursive:true})){
  if(!/\.(vue|ts)$/.test(file))continue
  const src=read('frontend/src/'+file)
    .replaceAll('${root}/${encodeURIComponent(id)}','/api/automations/{}')
    .replaceAll('${path(id)}','/api/automations/{}')
    .replaceAll('${path(task)}','/api/automations/{}')
  for(const [,raw] of src.matchAll(/['"`](\/api\/[^'"`\s?]+)/g)){
    const path=raw.replace('${query}','').replace(/\$\{[^}]+\}/g,'{}')
    assert(paths.has(path),file+' '+path)
    vue.add(path)
  }
}
console.log('Vue paths',vue.size)
export function audit(tools){
  // Python is used only by the test runner to read the reference registry.
  const code = `import json
from tools.registry import TOOL_SPECS
print(json.dumps({k:[v.tool_names,v.defer,v.default_enabled,v.timeout] for k,v in TOOL_SPECS.items()}))`
  const expected=JSON.parse(execFileSync('.venv/Scripts/python.exe',['-B','-c',code]))
  const actual=Object.fromEntries(tools.filter(t=>!['load_skill','read_skill_resource'].includes(t.name))
    .map(t=>[t.name,[t.tool_names,t.defer,t.default_enabled,t.timeout]]))
  assert.deepEqual(actual,expected)
  console.log('Routes',rs.size,'settings',Object.keys(actual).length,'tools',Object.values(actual).flatMap(v=>v[0]).length)
}
