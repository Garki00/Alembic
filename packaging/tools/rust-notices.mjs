import { execFileSync } from 'node:child_process'
import { copyFileSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join, dirname } from 'node:path'
const dest = process.argv[2]
const cargo = (...args) => execFileSync('cargo', [...args,'--manifest-path','rust/backend/Cargo.toml','--locked','--offline'], {encoding:'utf8',maxBuffer:32*1024*1024})
const target = 'x86_64-pc-windows-msvc'
const meta = JSON.parse(cargo('metadata','--format-version','1','--filter-platform',target))
const tree = new Set(cargo('tree','--target',target,'--edges','normal,build','--prefix','none','--format','{p}').split(/\r?\n/).map(line=>line.split(' ').slice(0,2).join(' ')))
const notices = []
// 七个锁定版本的 crate 未附单独许可文件。只复用同一依赖树的标准条款，
// 作者和已知版权声明取自实际包，不把模板项目的版权归给其他项目。
function terms(source,file) {
  const pkg=meta.packages.find(p=>p.name+' v'+p.version===source)
  if(!pkg)throw Error('需要重新核对许可模板 '+source)
  return readFileSync(join(dirname(pkg.manifest_path),file),'utf8')
}
function supplement(name,dir){
  switch(name){
    case 'match_token v0.35.0':
      return terms('html5ever v0.35.0','LICENSE-MIT')
    case 'selectors v0.31.0':
      return terms('cssparser v0.35.0','LICENSE')
    case 'fxhash v0.2.1':
      return readFileSync(join(dir,'lib.rs'),'utf8').split(/\r?\n\r?\n/)[0]+'\n'+terms('html5ever v0.35.0','LICENSE-APACHE')
    case 'mac v0.1.1':
      return terms('html5ever v0.35.0','LICENSE-APACHE')
    case 'adobe-cmap-parser v0.4.1':
    case 'pdf-extract v0.10.0':
    case 'type1-encoding-parser v0.1.1': {
      const mit=terms('html5ever v0.35.0','LICENSE-MIT')
      const start=mit.indexOf('Permission is hereby granted')
      if(start<0)throw Error('MIT 许可模板已变更')
      return mit.slice(start)
    }
    default: throw Error('需另行核对许可文本 '+name)
  }
}
for(const pkg of meta.packages){
  const name = pkg.name+' v'+pkg.version
  if(!pkg.source || !tree.has(name)) continue
  const dir = dirname(pkg.manifest_path)
  const files = readdirSync(dir,{withFileTypes:true}).filter(f=>f.isFile() && /^(licen[cs]es?|copying|notice)([._-]|$)/i.test(f.name))
  notices.push(name+' — '+(pkg.license||pkg.license_file||'UNKNOWN')+'\n'+(pkg.repository||pkg.source))
  for(const file of files) notices.push(readFileSync(join(dir,file.name),'utf8'))
  if(!files.length){
    notices.push('Source: https://crates.io/crates/'+pkg.name+'/'+pkg.version,
      'Cargo authors: '+pkg.authors.join(', '),supplement(name,dir))
  }
}
if(!notices.length)throw Error('Rust 依赖清单为空')
writeFileSync(join(dest,'rust-notices.txt'),notices.join('\n\n'))
copyFileSync(join(meta.target_directory,'release','alembic-backend.exe'),join(dest,'alembic-backend.exe'))
