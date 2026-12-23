import assert from 'node:assert/strict'

import fs from 'node:fs'
const read=f=>fs.readFileSync(f,'utf8'),norm=p=>p.replace(/\{[^}]+\}/g,'{}')
const baseline=JSON.parse(read(new URL('./legacy-contract.json',import.meta.url)))
const rs=new Set()
for(const f of ['http','settings_api','extensions','automations/mod']){
for(const [,path,methods] of read('rust/backend/src/'+f+'.rs').matchAll(/\.route\(\s*"([^"]+)"\s*,([\s\S]*?)(?=\n\s*\.(?:route\(|layer\(|with_state\(|merge\()|\n\})/g)){
 for(const [,verb] of methods.matchAll(/\b(get|post|put|delete|patch)\(/g))rs.add(verb+' '+norm(path))
}}
assert.deepEqual(rs,new Set(baseline.routes))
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
  const expected=baseline.tools
  const actual=Object.fromEntries(tools.filter(t=>!['load_skill','read_skill_resource'].includes(t.name))
    .map(t=>[t.name,[t.tool_names,t.defer,t.default_enabled,t.timeout]]))
  assert.deepEqual(actual,expected)
  console.log('Routes',rs.size,'settings',Object.keys(actual).length,'tools',Object.values(actual).flatMap(v=>v[0]).length)
}
