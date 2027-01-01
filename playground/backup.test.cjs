// Exercise the actual editor handlers without a DOM or a user's stored projects.
const assert = require('node:assert/strict')
const vm = require('node:vm')
const src = require('node:fs').readFileSync(__dirname + '/src/app.ts', 'utf8')
const zip = require('fflate')
function block(first, last) {
  const i = src.indexOf(first), j = src.indexOf(last, i)
  assert(i >= 0 && j > i)
  return src.slice(i,j)
}
const actions = {}
let output, alerts = 0
const files = { 'lib/入口.hlt':'start=HALT' }
const entry = Object.keys(files)[0]
const { saveProject, readZip, label } = vm.runInNewContext(
  block('const backupLimit', "on('save'") +
  block('function readZip(', "$('restore').onchange") +
  block('  const label = (v)', '  let g =') + '\n({saveProject, readZip, label})',
  { ...zip, files, entry, project:'P', folders:['lib', 'empty'], body:{},
    $: () => ({value:'123'}), modal:{close(){}}, dialog(){},
    button: (_, name, icon, fn) => actions[name] = fn,
    download: (_, data) => output = data, alert: () => alerts++ })
for (let i=0; i<9; i++) files[i+'.hlt'] = '#' + 'a'.repeat(1024*1024)
saveProject()
actions['下载 ZIP']()
const restored = readZip(output)
assert.equal(restored.entry, entry)
assert.equal(restored.seed, '123')
assert.deepEqual(Array.from(restored.folders), ['lib','empty'])
assert.deepEqual({...restored.files},files)
actions['下载 JSON']()
assert.deepEqual(JSON.parse(output).files,files)
const old = zip.zipSync({'P/P.json':zip.strToU8(JSON.stringify({entry, files:{[entry]:'old'}})),
  ['P/'+entry]:zip.strToU8('edited')})
assert.equal(readZip(old).files[entry],'edited')
files['over.hlt'] = 'a'.repeat(8*1024*1024)
output = null
saveProject()
actions['下载 ZIP']()
actions['下载 JSON']()
assert.equal(output,null)
assert.equal(alerts,2)
for (const max of [199999n, 1000000n, 99999999n, 10n**1000n]) {
  const labels = [0n,1n,2n,3n,4n].map(i => label(i*max/4n))
  assert.equal(new Set(labels).size,5)
}
console.log('ZIP, legacy ZIP, JSON, size checks and chart labels passed')
