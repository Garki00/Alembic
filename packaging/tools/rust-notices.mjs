import { execFileSync } from 'node:child_process'
import { copyFileSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join, dirname } from 'node:path'
const dest = process.argv[2]
const cargo = (...args) => execFileSync('cargo', [...args,'--manifest-path','rust/backend/Cargo.toml','--locked','--offline'], {encoding:'utf8',maxBuffer:32*1024*1024})
const target = 'x86_64-pc-windows-msvc'
const meta = JSON.parse(cargo('metadata','--format-version','1','--filter-platform',target))
const tree = new Set(cargo('tree','--target',target,'--edges','normal,build','--prefix','none','--format','{p}').split(/\r?\n/).map(line=>line.split(' ').slice(0,2).join(' ')))
const notices = []
for(const pkg of meta.packages){
  const name = pkg.name+' v'+pkg.version
  if(!pkg.source || !tree.has(name)) continue
  const dir = dirname(pkg.manifest_path)
  const files = readdirSync(dir,{withFileTypes:true}).filter(f=>f.isFile() && /^(licen[cs]es?|copying|notice)([._-]|$)/i.test(f.name))
  notices.push(name+' — '+(pkg.license||pkg.license_file||'UNKNOWN')+'\n'+(pkg.repository||pkg.source))
  for(const file of files) notices.push(readFileSync(join(dir,file.name),'utf8'))
  if(!files.length) console.warn('需另行核对许可文本',name)
}
if(!notices.length)throw Error('Rust 依赖清单为空')
writeFileSync(join(dest,'rust-notices.txt'),notices.join('\n\n'))
copyFileSync(join(meta.target_directory,'release','alembic-backend.exe'),join(dest,'alembic-backend.exe'))
