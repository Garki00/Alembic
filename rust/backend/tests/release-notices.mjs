// Offline verification against the exact release notice shipped with the sidecar.
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
const text=readFileSync(process.argv[2] || 'dist/alembic-rust/rust-notices.txt','utf8')
for(const [pkg,marker] of Object.entries({
  'adobe-cmap-parser v0.4.1':'Permission is hereby granted',
  'fxhash v0.2.1':'Copyright 2015 The Rust Project Developers',
  'mac v0.1.1':'Apache License',
  'match_token v0.35.0':'The html5ever Project Developers',
  'pdf-extract v0.10.0':'Permission is hereby granted',
  'selectors v0.31.0':'Mozilla Public License Version 2.0',
  'type1-encoding-parser v0.1.1':'Permission is hereby granted',
})){
  const section=text.split(/(?=^[\w-]+ v\d+\.\d+\.\d+.* — )/m).find(s=>s.startsWith(pkg+' — '))
  assert(section?.includes(marker),pkg)
  assert(section.includes('https://crates.io/crates/'+pkg.replace(' v','/')),pkg)
}
console.log('已核对七个依赖的许可正文与版本来源')
