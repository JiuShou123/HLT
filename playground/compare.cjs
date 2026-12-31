const fs = require('fs'),
  assert = require('assert'),
  vm = require('vm'),
  cli = process.argv[2]
const w = JSON.parse(
  fs.readFileSync('HLT.html', 'utf8').split('const WORKER=')[1].split('";')[0] +
    '"',
)
const tmp = fs.mkdtempSync(require('path').join(require('os').tmpdir(), 'hlt-check-'))
process.on('exit', () => fs.rmSync(tmp, { recursive: true, force: true }))
const examples = JSON.parse(fs.readFileSync('.build/examples.json', 'utf8'))
examples.nested = {
  'main.hlt': 'USE(std/math/add)\nA,B,C,D,E,F,G,H,I=0\nstart=add(I, HALT)',
  'std/math/add.hlt': '@(X, done)\nstart=INC(X,done)',
}
;(async () => {
  for (const [name, files] of Object.entries(examples)) {
    const dir = tmp + '/' + name
    for (const [file, data] of Object.entries(files)) {
      const f = dir + '/' + file
      fs.mkdirSync(require('path').dirname(f), { recursive: true })
      fs.writeFileSync(f, data)
    }
    for (const seed of name === '随机仲裁' ? ['2', '42'] : ['42']) {
      let raw = require('child_process').spawnSync(
        cli,
        [
          'run',
          dir + '/main.hlt',
          '--each-tick',
          '--seed',
          seed,
          '--ticks',
          '100',
        ],
        { encoding: 'utf8' },
      )
      if (raw.error) throw raw.error
      const rows = raw.stdout.split('\n').filter((s) => s.startsWith('tick='))
      assert(rows.length, raw.stderr)
      let frame
      const ctx = {
        TextDecoder,
        TextEncoder,
        atob,
        postMessage: (d) => {
          if (d.error) throw Error(d.error)
          frame = d.frame
        },
      }
      vm.runInNewContext(w, ctx)
      for (const [j, row] of rows.entries()) {
        await ctx.onmessage({
          data: j === 0 ? [files, 'main.hlt', seed] : null,
        })
        assert.equal(frame.tick, j)
        assert.deepEqual(
          Array.from(frame.values),
          row
            .trim()
            .split(/\s+/)
            .slice(1)
            .map((x) => x.split('=').at(-1)),
        )
      }
      console.log(name, seed, rows.length, 'frames OK')
    }
  }
})()
