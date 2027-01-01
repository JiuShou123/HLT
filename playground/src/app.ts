import { openLibrary } from './storage'
import { zipSync, unzipSync, strToU8, strFromU8 } from 'fflate'
import { EditorView } from '@codemirror/view'
import { editorState, execution } from './editor'
import { diagnostic, setRepositoryPaths } from './assistance'
import { icons, demos } from './data'
const $ = (id) => document.getElementById(id)
const escape = (s) =>
  String(s)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
function icon(name) {
  return (
    '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">' +
    icons[name]
      .map(
        ([tag, { key, ...attrs }]) =>
          '<' +
          tag +
          ' ' +
          Object.entries(attrs)
            .map(([k, v]) => k + '="' + v + '"')
            .join(' ') +
          '/>',
      )
      .join('') +
    '</svg>'
  )
}
document
  .querySelectorAll('[data-i]')
  .forEach((b) => b.insertAdjacentHTML('afterbegin', icon(b.dataset.i)))
function on(id, fn) {
  $(id).onclick = fn
}
function button(parent, title, ico, fn, label = '') {
  const b = document.createElement('button')
  b.title = title
  b.setAttribute('aria-label', title)
  b.innerHTML = icon(ico) + escape(label)
  b.onclick = fn
  parent.append(b)
  return b
}
const modal = $('modal'),
  body = $('body')
function dialog(title, large = false) {
  modal.classList.toggle('large', large)
  modal.querySelector('h2').textContent = title
  body.replaceChildren()
  if (!modal.open) modal.showModal()
}
modal.onclick = (e) => {
  if (e.target === modal && e.target.getBoundingClientRect().left > e.clientX)
    modal.close()
}
function download(name, data) {
  let a = document.createElement('a')
  a.href = URL.createObjectURL(
    new Blob([data], {
      type: name.endsWith('.zip')
        ? 'application/zip'
        : 'text/plain;charset=utf-8',
    }),
  )
  a.download = name
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 1000)
}
let folders = new Set<string>()
const collapsed = new Set<string>()
const hiddenNodes = new Set<string>()
const basename = (path) => path.split('/').at(-1)
const parentOf = (path) => path.slice(0, Math.max(0, path.lastIndexOf('/')))
const join = (dir, name) => (dir ? dir + '/' + name : name)
const validPath = (path) =>
  typeof path === 'string' &&
  path
    .split('/')
    .every(
      (part) =>
        part.trim() &&
        part !== '.' &&
        part !== '..' &&
        !/[\\:\x00-\x1f]/.test(part),
    )
function parents(path) {
  const result = []
  for (let d = parentOf(path); d; d = parentOf(d)) result.push(d)
  return result
}
let files = {},
  entry = '',
  active = '',
  tabs = [],
  project = '',
  states = new Map(),
  view,
  worker,
  timer,
  guard,
  frames = [],
  pos = 0,
  playing = false,
  loading = false,
  waiting = false,
  table = false,
  first = 0,
  err = '',
  errorFile = '',
  errorLine = 0
const workerURL = URL.createObjectURL(
  new Blob([WORKER], { type: 'text/javascript' }),
)
const palette = [
  '#89baff',
  '#f2c37c',
  '#75dfc8',
  '#c9a0fc',
  '#f490a1',
  '#a8d67c',
  '#60cce5',
  '#e7ab86',
]
let store
let opening = false
const failed = new Set<string>()
let pending = 0
function saveStatus() {
  $('save').classList.toggle('error', failed.size > 0)
  $('save').title = failed.size
    ? '部分工程未保存，请下载备份后重新打开页面'
    : pending ? '正在保存…' : '保存工程 (Ctrl S)'
}
window.addEventListener('beforeunload', (e) => {
  if (pending || failed.size) {
    e.preventDefault()
    e.returnValue = true
  }
})
async function writeProject(name, snapshot) {
  pending++
  saveStatus()
  try {
    const target = await store.save(name, snapshot)
    failed.delete(name)
    if (target !== name && store.projects[name]?.files === snapshot?.files) {
      store.projects[target] = store.projects[name]
      delete store.projects[name]
      if (project === name) {
        project = target
        $('project').querySelector('span').textContent = project
      }
      fileList()
      alert('其他页面已更改或删除此工程。你的修改已另存为「' + target + '」。刷新后可查看最新工程列表。')
    }
  } catch {
    if (!snapshot) alert('删除失败，工程可能已在其他页面更改。请刷新后确认。')
    else failed.add(name)
  } finally {
    pending--
    saveStatus()
  }
}
function persist() {
  if (opening) return
  const snapshot = { files, folders: [...folders], entry, active, seed: $('seed').value }
  store.projects[project] = snapshot
  writeProject(project, snapshot)
}
function load(name, init?) {
  const saved = init ||
    store.projects[name] || { files: { ...demos[name] }, entry: 'main.hlt' }
  usedFiles = null
  project = name
  files = saved.files
  folders = new Set(saved.folders || [])
  for (const path of [...folders, ...Object.keys(files)])
    for (const d of parents(path)) folders.add(d)
  collapsed.clear()
  hiddenNodes.clear()
  entry = saved.entry
  active = ''
  states.clear()
  tabs = [entry]
  view?.destroy()
  view = null
  $('seed').value = saved.seed ?? '42'
  $('project').querySelector('span').textContent = name
  opening = !init && !!store.projects[name]
  switchFile(saved.active || entry)
  opening = false
  compile()
}
function change(name, text) {
  files[name] = text
  persist()
  invalidate()
}
setRepositoryPaths(() =>
  Object.keys(files).map((n) => {
    const from = active.split('/').slice(0, -1),
      to = n.slice(0, -4).split('/')
    while (from.length && from[0] === to[0] && to.length > 1) {
      from.shift()
      to.shift()
    }
    return '../'.repeat(from.length) + to.join('/')
  }),
)
function switchFile(name) {
  if (view) {
    states.set(active, view.state)
  }
  active = name
  for (const d of parents(name)) collapsed.delete(d)
  if (!tabs.includes(name)) tabs.push(name)
  const state =
    states.get(name) || editorState(files[name], (s) => change(name, s))
  if (view) view.setState(state)
  else view = new EditorView({ state, parent: $('editor') })
  persist()
  fileList()
  mark()
  cursor()
  document.body.classList.remove('peek')
}
$('editor').addEventListener('open-module', (e) => {
  const parts = e.detail.startsWith('/') ? [] : active.split('/').slice(0, -1)
  for (const v of e.detail.split('/')) {
    if (v === '..') parts.pop()
    else if (v && v !== '.') parts.push(v)
  }
  const n = parts.join('/').replace(/\.hlt$/, '') + '.hlt'
  if (Object.hasOwn(files, n)) switchFile(n)
})
function cursor() {
  if (!view) return
  const s = view.state,
    p = s.selection.main.head,
    l = s.doc.lineAt(p)
  $('position').textContent = '行 ' + l.number + '   列 ' + (p - l.from + 1)
}
document.addEventListener('selectionchange', cursor)
let usedFiles: Set<string> | null = null
function markFiles() {
  for (const row of $('tree').querySelectorAll('[data-path]')) {
    const path = row.dataset.path
    const role =
      path === entry
        ? '入口'
        : !usedFiles
          ? '待编译'
          : usedFiles.has(path)
            ? '接口'
            : '未使用'
    if (row.dataset.role === role) continue
    row.dataset.role = role
    const b = row.firstElementChild
    b.title = role + ' · ' + path
    b.setAttribute('aria-label', b.title)
    b.innerHTML =
      icon(
        role === '入口' ? 'play' : role === '接口' ? 'code-xml' : 'file-code-2',
      ) +
      '<span>' +
      escape(basename(path)) +
      '</span>'
  }
}
function fileList() {
  for (const id of ['tree', 'tabs', 'projects']) $(id).replaceChildren()
  for (const name of new Set([
    ...Object.keys(store.projects).filter((n) => !Object.hasOwn(demos, n)),
    ...Object.keys(demos),
  ])) {
    const row = document.createElement('div')
    row.className = 'projectRow'
    row.classList.toggle('chosen', name === project)
    button(row, name, 'folder-closed', () => load(name), name)
    if (Object.hasOwn(demos, name)) {
      const tag = document.createElement('small')
      tag.textContent = '示例'
      row.append(tag)
    } else
      button(row, '删除工程 ' + name, 'trash-2', () => {
        if (
          !confirm(
            '删除浏览器中的工程「' + name + '」及全部文件？此操作无法撤销。',
          )
        )
          return
        writeProject(name, null)
        failed.delete(name)
        delete store.projects[name]
        if (project === name)
          load(
            Object.keys(store.projects).find((k) => !Object.hasOwn(demos, k)) ||
              '双路汇流',
          )
        else fileList()
      })
    $('projects').append(row)
  }
  const children = new Map()
  for (const path of [...folders]
    .sort()
    .concat([entry, ...Object.keys(files).filter((n) => n !== entry)])) {
    const dir = parentOf(path)
    if (!children.has(dir)) children.set(dir, [])
    children.get(dir).push(path)
  }
  const pending = [...(children.get('') || [])].reverse()
  while (pending.length) {
    const name = pending.pop()
    const row = document.createElement('div')
    row.className = 'file' + (name === active ? ' active' : '')
    row.style.marginLeft = (name.split('/').length - 1) * 13 + 'px'
    if (folders.has(name)) {
      const open = !collapsed.has(name)
      row.classList.add('folder')
      button(
        row,
        name,
        open ? 'folder-open' : 'folder-closed',
        () => {
          if (open) collapsed.add(name)
          else collapsed.delete(name)
          fileList()
        },
        basename(name),
      ).setAttribute('aria-expanded', String(open))
      button(row, '在 ' + name + ' 中新建文件', 'file-plus-2', () =>
        newFile('', name),
      )
      button(row, '在 ' + name + ' 中新建文件夹', 'folder-plus', () =>
        newFolder(name),
      )
      if (open) pending.push(...[...(children.get(name) || [])].reverse())
    } else {
      button(
        row,
        name === entry ? '入口 · ' + name : name,
        'code-xml',
        () => switchFile(name),
        basename(name),
      )
      row.dataset.path = name
      button(row, '文件选项', 'settings-2', () => options(name))
    }
    $('tree').append(row)
  }
  for (const name of tabs) {
    let tab = document.createElement('div')
    tab.className = 'tab' + (active === name ? ' selected' : '')
    button(tab, name, 'code-xml', () => switchFile(name), basename(name))
    if (tabs.length > 1)
      button(tab, '关闭选项卡', 'x', () => {
        tabs = tabs.filter((n) => n !== name)
        if (name === active) switchFile(tabs.at(-1))
        else fileList()
      })
    $('tabs').append(tab)
  }
  $('tabs')
    .querySelector('.selected')
    ?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  markFiles()
}
function options(n) {
  dialog(n)
  function act(title, ico, fn) {
    button(
      body,
      title,
      ico,
      () => {
        modal.close()
        fn()
      },
      title,
    )
  }
  if (n !== entry)
    act('设为编译入口', 'play', () => {
      entry = n
      switchFile(n)
      compile()
    })
  act('下载文件', 'download', () => download(basename(n), files[n]))
  act('重命名', 'pencil', () => newFile(n))
  if (n !== entry)
    act('删除文件', 'trash-2', () => {
      if (confirm('删除 ' + n + '？')) {
        invalidate()
        delete files[n]
        tabs = tabs.filter((t) => t !== n)
        states.delete(n)
        if (active === n) {
          view.destroy()
          view = null
        }
        switchFile(entry)
      }
    })
}
function askName(title, initial, placeholder, accept) {
  dialog(title)
  const inp = document.createElement('input')
  inp.value = initial
  inp.placeholder = placeholder
  body.append(inp)
  const submit = button(
    body,
    '确定',
    'check',
    () => {
      const error = accept(inp.value.trim())
      if (error) {
        inp.setCustomValidity(error)
        inp.reportValidity()
        return
      }
      modal.close()
      view.focus()
    },
    '确定',
  )
  inp.oninput = () => inp.setCustomValidity('')
  inp.onkeydown = (e) => {
    if (e.key !== 'Enter' || e.isComposing) return
    // Consume Enter before the dialog hands focus back to CodeMirror.
    e.preventDefault()
    e.stopPropagation()
    if (!e.repeat) submit.click()
  }
  inp.focus()
  if (!initial.endsWith('/')) inp.select()
  else inp.setSelectionRange(initial.length, initial.length)
}
function newProject() {
  askName('新建工程', unique('新工程'), '工程名', (name) => {
    if (
      !validPath(name) ||
      name.includes('/') ||
      name in store.projects ||
      name in demos
    )
      return '工程名无效或已存在'
    load(name, { files: { 'main.hlt': 'start = HALT\n' }, entry: 'main.hlt' })
  })
}
function createPath(path) {
  if (
    !validPath(path) ||
    folders.has(path) ||
    [path, ...parents(path)].some((n) => Object.hasOwn(files, n))
  )
    return false
  for (const d of parents(path)) {
    folders.add(d)
    collapsed.delete(d)
  }
  return true
}
function newFolder(dir = '') {
  askName('新建文件夹', join(dir, ''), '例如 std 或 std/math', (path) => {
    if (!createPath(path)) return '路径无效或已存在'
    folders.add(path)
    persist()
    fileList()
  })
}
function newFile(old = '', dir = '') {
  askName(
    old ? '重命名' : '新建文件',
    old || join(dir, ''),
    '例如 std/add.hlt',
    (value) => {
      const name = value.replace(/\.hlt$/, '') + '.hlt'
      if (basename(name) === '.hlt' || !createPath(name))
        return '文件路径无效或已存在'
      invalidate()
      files[name] = old ? files[old] : ''
      if (old) {
        delete files[old]
        states.delete(old)
        if (entry === old) entry = name
        tabs = tabs.filter((n) => n !== old)
        if (active === old) {
          view.destroy()
          view = null
        }
      }
      switchFile(name)
    },
  )
}
on('new', () => newFile())
on('newFolder', () => newFolder())
on('newProject', newProject)
const backupLimit = 16 * 1024 * 1024
const manifest = '.hlt-project.json'
function saveProject() {
  dialog('保存工程 · ' + project)
  const meta = { name: project, entry, seed: $('seed').value, folders: [...folders] }
  const tooLarge = () => alert('备份超过 16 MiB 恢复上限，请拆分工程或逐个下载文件。')
  button(
    body,
    '下载 ZIP',
    'folder-closed',
    () => {
      const prefix = project + '/'
      const archive = Object.create(null)
      for (const folder of folders)
        archive[prefix + folder + '/'] = new Uint8Array()
      for (const [path, text] of Object.entries(files))
        archive[prefix + path] = strToU8(text)
      archive[prefix + project + '.json'] = strToU8(JSON.stringify(meta))
      if (Object.values(archive).reduce((n, bytes) => n + bytes.length, 0) > backupLimit)
        return tooLarge()
      const zip = zipSync(archive)
      if (zip.length > backupLimit) return tooLarge()
      download(project + '.zip', zip)
      modal.close()
    },
    '下载 ZIP · 工程文件夹和 JSON',
  )
  button(
    body,
    '下载 JSON',
    'file-code-2',
    () => {
      const json = JSON.stringify({ ...meta, files }, null, 2)
      if (strToU8(json).length > backupLimit) return tooLarge()
      download(project + '.json', json)
      modal.close()
    },
    '下载 JSON · 单文件工程',
  )
}
on('save', saveProject)
on('open', () => {
  dialog('导入到「' + project + '」')
  for (const [id, label, ico] of [
    ['import', '选择 HLT 文件（可多选）', 'files'],
    ['directory', '选择文件夹（保留目录层级）', 'folder-open'],
    ['restore', '另开工程（ZIP / JSON）', 'boxes'],
  ])
    button(
      body,
      label,
      ico,
      () => {
        modal.close()
        $(id).click()
      },
      label,
    )
})
async function mergeFiles(e) {
  const list = Array.from(e.target.files).filter((f) => f.name.endsWith('.hlt'))
  e.target.value = ''
  if (!list.length) return alert('没有找到 .hlt 文件')
  if (list.reduce((sum, f) => sum + f.size, 0) > 2 * 1024 * 1024)
    return alert('单次导入的 HLT 文件总大小不能超过 2 MiB')
  const target = files
  try {
    const entries = await Promise.all(
      list.map(async (f) => [f.webkitRelativePath || f.name, await f.text()]),
    )
    if (target !== files) return alert('工程已切换，请重新导入')
    const incoming = Object.fromEntries(entries)
    if (Object.keys(incoming).length !== entries.length)
      return alert('所选文件重名，请分批导入')
    for (const [path] of entries) {
      if (
        !validPath(path) ||
        folders.has(path) ||
        parents(path).some(
          (d) => Object.hasOwn(files, d) || Object.hasOwn(incoming, d),
        )
      )
        return alert('路径无效或与已有目录冲突：' + path)
    }
    const duplicates = entries.filter(([path]) => Object.hasOwn(files, path))
    if (
      duplicates.length &&
      !confirm(
        '覆盖 ' +
          duplicates.length +
          ' 个同名文件？取消将保留原工程。\n' +
          duplicates
            .slice(0, 6)
            .map(([n]) => n)
            .join('\n'),
      )
    )
      return
    invalidate()
    for (const [path, text] of entries) {
      for (const d of parents(path)) {
        folders.add(d)
        collapsed.delete(d)
      }
      files[path] = text
      states.delete(path)
    }
    if (Object.hasOwn(incoming, active)) {
      view.destroy()
      view = null
    }
    switchFile(entries.length === 1 ? entries[0][0] : active)
    if (entries.length === 1)
      $('tree').querySelector('.active')?.scrollIntoView({ block: 'nearest' })
  } catch {
    alert('文件读取失败，请重试')
  }
}
$('import').onchange = mergeFiles
$('directory').onchange = mergeFiles
function readZip(buffer) {
  let total = 0
  const content = unzipSync(new Uint8Array(buffer), {
    filter: ({ name, originalSize }) => {
      if (
        !name.endsWith('.json') &&
        !name.endsWith('.hlt') &&
        !name.endsWith('/')
      )
        return false
      total += originalSize
      if (total > backupLimit) throw Error()
      return true
    },
  })
  const paths = Object.keys(content)
  const root = paths[0]?.split('/')[0]
  const prefix =
    root &&
    paths.every((k) => k.startsWith(root + '/')) &&
    Object.hasOwn(content, root + '/' + root + '.json')
      ? root + '/'
      : ''
  const metadata = content[prefix ? prefix + root + '.json' : manifest]
  const meta = metadata ? JSON.parse(strFromU8(metadata)) : {}
  const data = Object.fromEntries(
    Object.entries(content)
      .filter(([k]) => k.endsWith('.hlt'))
      .map(([k, v]) => [k.slice(prefix.length), strFromU8(v)]),
  )
  return {
    files: data,
    folders: paths
      .filter((k) => k !== prefix && k.endsWith('/'))
      .map((k) => k.slice(prefix.length, -1)),
    entry: meta.entry ?? 'main.hlt',
    seed: meta.seed,
  }
}
$('restore').onchange = async (e) => {
  const [file] = e.target.files
  e.target.value = ''
  if (!file) return
  try {
    if (file.size > backupLimit) throw Error()
    const obj = file.name.endsWith('.zip')
      ? readZip(await file.arrayBuffer())
      : JSON.parse(await file.text())
    if (
      !obj.files ||
      typeof obj.entry !== 'string' ||
      !Object.hasOwn(obj.files, obj.entry) ||
      !Array.isArray(obj.folders ?? []) ||
      ![...Object.keys(obj.files), ...(obj.folders ?? [])].every(
        (k) =>
          validPath(k) && !parents(k).some((d) => Object.hasOwn(obj.files, d)),
      ) ||
      (obj.folders ?? []).some((k) => Object.hasOwn(obj.files, k)) ||
      !Object.entries(obj.files).every(
        ([k, v]) => k.endsWith('.hlt') && typeof v === 'string',
      )
    )
      throw Error()
    const name = file.name.replace(/\.(zip|json)$/, '')
    load(
      validPath(name) &&
        !name.includes('/') &&
        !(name in store.projects) &&
        !(name in demos)
        ? name
        : unique('导入工程'),
      {
        files: obj.files,
        folders: obj.folders,
        entry: obj.entry,
        seed: String(obj.seed ?? 42),
      },
    )
  } catch {
    alert('无法读取工程，请选择有效的工程 ZIP 或JSON 文件（最多 16 MiB）')
  }
}
function unique(s) {
  let n = 1
  while (store.projects[s + ' ' + n]) n++
  return s + ' ' + n
}
on('project', () => {
  dialog('工程')
  button(
    body,
    '导出工程',
    'download',
    () => {
      saveProject()
    },
    '导出工程',
  )
  button(
    body,
    '导入工程',
    'folder-open',
    () => {
      modal.close()
      $('restore').click()
    },
    '另开工程（ZIP / JSON）',
  )
  button(
    body,
    '新建工程',
    'plus',
    () => {
      modal.close()
      newProject()
    },
    '新建工程',
  )
  for (const name of Object.keys(store.projects).filter((k) => !(k in demos)))
    button(
      body,
      name,
      'folder-closed',
      () => {
        modal.close()
        load(name)
      },
      name,
    )
  if (demos[project])
    button(
      body,
      '恢复当前示例',
      'rotate-ccw',
      () => {
        if (confirm('恢复当前示例会覆盖对它的修改，继续吗？')) {
          modal.close()
          delete store.projects[project]
          load(project)
        }
      },
      '恢复当前示例',
    )
})
on('about', () => {
  dialog('HLT Playground')
  body.innerHTML =
    '<p>0.2.0-dev · Rust / WebAssembly</p><p>Ctrl + Enter　编译入口文件<br>F5　运行 / 暂停　　F10　单拍<br>Ctrl + S　保存工程（ZIP / JSON）</p><p>编译只初始化节点。滚轮缩放时间轴，拖动平移，点击跳到该拍。定位按钮恢复跟随。拖动底部滑条可回看已记录的拍。重置清空记录并沿用当前种子。</p><p>工程自动保存在当前浏览器的 IndexedDB 中。清除站点数据会丢失本地副本，请下载重要工程留存。</p>'
  if (location.protocol === 'https:') {
    button(body, '下载离线版', 'download', () => {
      const link = document.createElement('a')
      link.href = './HLT.html'
      link.download = 'HLT.html'
      link.click()
    }, '下载离线版 HLT.html')
  }
  body.append($('licenses').content.cloneNode(true))
})
on('left', () =>
  document.body.classList.toggle(innerWidth <= 1000 ? 'peek' : 'hide-left'),
)
on('right', () => document.body.classList.toggle('hide-right'))
on('flat', () => {
  if (!source) return
  dialog('展开 · HLT-Core', true)
  const actions = document.createElement('div')
  actions.className = 'flatActions'
  body.append(actions)
  const flat = source
  button(
    actions,
    '下载展开文件',
    'download',
    () => download('flat.hlt', flat),
    'flat.hlt',
  )
  let pre = document.createElement('pre')
  const copy = button(
    actions,
    '复制展开源码',
    'copy',
    async () => {
      let ok = false
      try {
        await navigator.clipboard.writeText(flat)
        ok = true
      } catch {
        const range = document.createRange()
        range.selectNodeContents(pre)
        const selection = getSelection()
        selection.removeAllRanges()
        selection.addRange(range)
        try {
          ok = document.execCommand('copy')
        } catch {}
        if (ok) selection.removeAllRanges()
      }
      copy.innerHTML = ok ? icon('check') + '已复制' : '已选中，请按 Ctrl+C'
    },
    '复制',
  )
  pre.textContent = flat
  body.append(pre)
})
let names = [],
  aliases = [],
  layer = '',
  source = '',
  roots = 0,
  dirty = false
function pause() {
  playing = false
  waiting = false
  clearTimeout(timer)
}
function clear() {
  pause()
  clearTimeout(guard)
  worker?.terminate()
  worker = null
  frames = []
  pos = first = 0
  resetChart()
  loading = false
  usedFiles = null
  markFiles()
  layer = source = err = errorFile = ''
  errorLine = 0
}
function invalidate() {
  if (dirty) return
  clear()
  dirty = true
  queueMicrotask(render)
}
$('seed').oninput = () => {
  persist()
  invalidate()
}
function fail(s) {
  clear()
  err = s
  dirty = false
  let m = s.match(/^(.*?\.hlt):\s*(?:line )?(\d+):?\s*(.*)/)
  if (m) {
    errorFile = m[1]
    errorLine = +m[2]
    if (Object.hasOwn(files, errorFile) && active !== errorFile)
      switchFile(errorFile)
  }
  render()
}
function request(input) {
  loading = true
  guard = setTimeout(() => fail('计算超时，请检查程序或减少执行流。'), 6000)
  worker.postMessage(input)
}
function compile(action = '') {
  clear()
  dirty = false
  playing = action === 'run'
  waiting = playing || action === 'step'
  let seed = $('seed').value.trim()
  if (!/^\d{1,20}$/.test(seed) || BigInt(seed) > 18446744073709551615n)
    return fail('种子须为 0 至 2⁶⁴−1 的整数')
  const current = (worker = new Worker(workerURL))
  worker.onerror = (e) => {
    if (worker === current) fail(e.message || '无法启动 Worker')
  }
  worker.onmessage = ({ data }) => {
    if (worker !== current) return
    clearTimeout(guard)
    loading = false
    if (data.error) {
      if (!frames.length) return fail(data.error)
      pause()
      frames.at(-1).status = '停止 · ' + data.error
      render()
      return
    }
    if (!frames.length) {
      const f = data.frame
      layer = f.layer
      initial = [...f.values]
      source = f.flat
      usedFiles = new Set(f.used)
      markFiles()
      names = f.names
      roots = f.root
      aliases = f.aliases
    }
    for (const [name, value] of data.frame.added) {
      names.push(name)
      initial.push(value)
    }
    frames.push(data.frame)
    const limit = Math.min(
      2048,
      Math.max(130, Math.floor(60000 / Math.max(1, names.length))),
    )
    if (frames.length > limit) {
      const drop = frames.length - limit
      frames.splice(0, drop)
      pos = Math.max(0, pos - drop)
      first += drop
    }
    if (waiting) {
      waiting = false
      advance()
    } else render()
  }
  request([files, entry, seed])
  render()
}
function advance() {
  if (pos < frames.length - 1) {
    pos++
    if (frames[pos].status !== '就绪') pause()
    render()
  } else if (frames.length && frames[pos].status === '就绪') {
    waiting = true
    if (!loading) request(null)
    renderPlayback(frames[pos])
    return
  } else {
    pause()
    render()
  }
  if (playing) timer = setTimeout(playTick, 1000 / parseInt($('speed').value))
}
function playTick() {
  if (playing) advance()
}
on('build', () => compile())
on('reset', () => {
  compile()
})
on('run', () => {
  if (playing) {
    pause()
    render()
    return
  }
  if (!frames.length) return compile('run')
  if (frames[pos].status !== '就绪') {
    if (first) return compile('run')
    following = true
    pos = 0
  }
  playing = true
  advance()
})
on('step', () => {
  pause()
  if (!frames.length) compile('step')
  else advance()
})
function go(i, reveal = true) {
  pause()
  pos = Math.max(0, Math.min(i, frames.length - 1))
  if (reveal && (pos + first < leftTick || pos + first > leftTick + visible))
    following = true
  render()
}
on('back', () => go(pos - 1))
on('forward', () => $('step').click())
$('seek').oninput = (e) => go(+e.target.value)
$('root').onchange = render
on('chart', () => {
  table = false
  render()
})
on('table', () => {
  table = true
  render()
})
document.addEventListener('keydown', (e) => {
  if (modal.open) return
  const id =
    e.key === 'F5'
      ? 'run'
      : e.key === 'F10'
        ? 'step'
        : e.ctrlKey || e.metaKey
          ? { s: 'save', Enter: 'build' }[e.key]
          : null
  if (id) {
    e.preventDefault()
    $(id).click()
  }
})
function mark() {
  const lines =
    frames[pos]?.lines
      ?.filter(([n]) => (n || entry) === active)
      .map((x) => x[1]) || []
  view.dispatch({
    effects: [
      execution.of(lines),
      diagnostic.of(active === errorFile ? errorLine : 0),
    ],
  })
}
const valueAt = (frame, i) => frame.values[i] ?? initial[i]
const diff = (n) =>
  pos ? BigInt(frames[pos].values[n]) - BigInt(valueAt(frames[pos - 1], n)) : 0n
function renderPlayback(f) {
  $('state').textContent =
    err ||
    (dirty
      ? '待编译'
      : !f
        ? '编译中…'
        : playing
          ? '运行中'
          : f.status === '就绪' && pos
            ? '已暂停'
            : f.status)
  $('state').title = err || f?.divergence?.join(':') || '编译入口 · ' + entry
  $('state').className = err || f?.status === '零时间发散' ? 'error' : ''
  $('state').style.setProperty(
    '--tone',
    err || f?.status === '零时间发散'
      ? '#ff9b8f'
      : playing
        ? '#75dfc8'
        : '#efcc90',
  )
  $('run').innerHTML = playing ? icon('pause') + '暂停' : icon('play') + '运行'
  $('step').disabled = !!(f && f.status !== '就绪') || loading
  $('run').disabled = loading && !playing
  $('forward').disabled = !f || $('step').disabled
}
function render() {
  const f = frames[pos]
  renderPlayback(f)
  $('mode').textContent = layer
  $('flat').title = layer === 'HLT-Dynamic' ? '递归工程无法静态展开' : '展开为 HLT-Core'
  $('flat').disabled = !source
  $('only').style.visibility =
    !f || f.values.length === roots ? 'hidden' : 'visible'
  $('stats').textContent = (f?.tick ?? 0) + ' 拍　' + (f?.steps ?? 0) + ' 微步'
  $('seek').max = String(Math.max(frames.length - 1, 0))
  $('seek').value = pos
  const end = frames.at(-1)
  $('progress').textContent = !f
    ? '—'
    : end.status === '已停机'
      ? f.tick + ' / ' + end.tick
      : f.tick + ' 拍'
  $('progress').title = end ? '已记录 ' + first + ' 至 ' + end.tick + ' 拍' : ''
  $('back').disabled = !pos
  $('reset').disabled = !f && !loading
  $('chart').classList.toggle('chosen', !table)
  $('table').classList.toggle('chosen', table)
  mark()
  const n = f ? ($('root').checked ? roots : f.values.length) : 0
  $('count').textContent = f ? n : ''
  if (!n) {
    rowNames = null
    $('nodes').innerHTML =
      '<div class="empty">' +
      (f ? '无节点' : dirty ? '编译后查看节点' : '') +
      '</div>'
  } else {
    if (rowNames !== names || nodeRows.length !== n) createRows(n)
    for (let i = 0; i < n; i++) {
      const cells = nodeRows[i].cells,
        d = diff(i),
        [inc, dec] = f.requests[i]
      if (cells[2].textContent !== f.values[i])
        cells[2].textContent = f.values[i]
      cells[2].classList.toggle('changed', !!d)
      cells[3].title = 'INC × ' + inc + '　DEC × ' + dec
      cells[3].className = d > 0 ? 'plus' : d < 0 ? 'minus' : 'dim'
      const delta = d > 0 ? '+' + d : d < 0 ? String(d) : '—'
      if (cells[3].textContent !== delta) cells[3].textContent = delta
    }
  }
  plot()
}
let rowNames = null,
  nodeRows = []
const tone = (i) =>
  palette[i] || 'hsl(' + Math.round((i * 137.508) % 360) + ',70%,72%)'
function createRows(n) {
  rowNames = names
  const titles = Array.from({ length: n }, () => [])
  for (const [a, i] of aliases) titles[i]?.push(a)
  const rows = names
    .slice(0, n)
    .map(
      (name, i) =>
        '<tr><td title="' +
        escape(titles[i].join(', ') || name) +
        '"><label><input type="checkbox" style="accent-color:' +
        tone(i) +
        '" ' +
        (hiddenNodes.has(name) ? '' : 'checked') +
        '>' +
        escape(name) +
        '</label></td><td class="dim">' +
        initial[i] +
        '</td><td class="now"></td><td></td></tr>',
    )
  $('nodes').innerHTML =
    '<table><thead><tr><th><label><input type="checkbox" id="allNodes" aria-label="全选显示的节点">名称</label></th><th>初值</th><th>当前</th><th>变化</th></tr></thead><tbody>' +
    rows.join('') +
    '</tbody></table>'
  nodeRows = $('nodes').querySelectorAll('tbody tr')
  $('nodes').onclick = (e) => {
    if (e.target.closest('label, input')) return
    const row = e.target.closest('tbody tr')
    if (!row) return
    const selection = window.getSelection()
    if (
      selection &&
      !selection.isCollapsed &&
      row.contains(selection.anchorNode)
    )
      return
    row.querySelector('input').click()
  }
  $('nodes').onchange = (e) => {
    const input = e.target
    const toggle = (i) =>
      input.checked ? hiddenNodes.delete(names[i]) : hiddenNodes.add(names[i])
    if (input.id === 'allNodes')
      nodeRows.forEach((r, i) => {
        toggle(i)
        r.querySelector('input').checked = input.checked
      })
    else toggle(input.closest('tr').sectionRowIndex)
    plot()
  }
}
let initial = []
const box = $('plot')
let inset = 0,
  span = 0
const defaultWidth = 48
let width = defaultWidth,
  visible = 0,
  leftTick = 0,
  following = true,
  drag = null
function resetChart() {
  width = defaultWidth
  following = true
  leftTick = 0
  visible = 0
  drag = null
}
function clampLeft(t) {
  return Math.max(
    first,
    Math.min(first + frames.length - 1 - visible, Math.round(t)),
  )
}
function plot() {
  const count = frames.length ? ($('root').checked ? roots : frames[pos].values.length) : 0
  const indices = []
  for (let i = 0; i < count; i++)
    if (!hiddenNodes.has(names[i])) indices.push(i)
  const n = indices.length
  if ($('allNodes')) {
    $('allNodes').checked = n === count
    $('allNodes').indeterminate = n > 0 && n < count
  }
  box.title = table ? '' : '滚轮缩放 · 拖动平移 · 点击选拍'
  $('navigation').hidden = table
  visible = Math.max(0, Math.min(width, frames.length - 1))
  leftTick = clampLeft(following ? first + pos - visible : leftTick)
  $('in').disabled = !n || visible <= 2
  $('out').disabled = !n || visible >= frames.length - 1
  $('follow').disabled = !n
  $('follow').classList.toggle('tracking', following)
  const offset = leftTick - first
  if (!n) {
    span = 0
    box.innerHTML = count ? '<div class="empty">勾选节点以查看变化</div>' : ''
    return
  }
  if (table) {
    const a = Math.max(0, Math.min(pos - 12, frames.length - 32))
    let old = box.scrollLeft
    box.innerHTML =
      '<table><thead><tr><th>拍</th>' +
      indices.map((i) => '<th>' + escape(names[i]) + '</th>').join('') +
      '</tr></thead><tbody>' +
      frames
        .slice(a, a + 32)
        .map(
          (f, j) =>
            '<tr data-pos="' +
            (a + j) +
            '" class="' +
            (a + j === pos ? 'active' : '') +
            '"><td>' +
            f.tick +
            '</td>' +
            indices.map((i) => '<td>' + valueAt(f, i) + '</td>').join('') +
            '</tr>',
        )
        .join('') +
      '</tbody></table>'
    box
      .querySelectorAll('tr[data-pos]')
      .forEach((r) => (r.onclick = () => go(+r.dataset.pos)))
    box.scrollLeft = old
    box.scrollTop =
      box.querySelector('.active').offsetTop - box.clientHeight / 2
    return
  }
  const w = box.clientWidth,
    h = box.clientHeight
  if (!w || !h) return
  let m = 1n
  const windowFrames = frames.slice(offset, offset + visible + 1)
  for (let f of windowFrames)
    for (const i of indices)
      if (BigInt(valueAt(f, i)) > m) m = BigInt(valueAt(f, i))
  const top = 16,
    bottom = h - 25,
    last = visible
  inset = m > 99999n ? 90 : m > 999n ? 50 : 37
  span = w - inset - 22
  const x = (j) => inset + (span * j) / (last || 1)
  const y = (v) =>
    bottom - (Number((BigInt(v) * 100000n) / m) / 100000) * (bottom - top)
  const label = (v) => {
    const digits = String(v)
    if (digits.length <= 6) return digits
    // Round three significant digits without converting the counter to Number.
    const n = Math.round(Number(digits.slice(0, 4)) / 10)
    return n === 1000 ? '1e' + digits.length : n / 100 + 'e' + (digits.length - 1)
  }
  let g =
    '<svg xmlns="http://www.w3.org/2000/svg" style="cursor:crosshair;font:11px var(--mono)" fill="#8798ac">'
  const grid = Math.min(h < 120 ? 2 : 4, Number(m))
  for (let i = 0; i <= grid; i++) {
    const v = (m * BigInt(i)) / BigInt(grid)
    g +=
      '<path stroke="#303944" stroke-dasharray="3 4" d="M' +
      inset +
      ' ' +
      y(v) +
      'h' +
      span +
      '"/><text text-anchor="end" x="' +
      (inset - 10) +
      '" y="' +
      (y(v) + 4) +
      '">' +
      label(v) +
      '</text>'
  }
  const steps = Math.min(
    last,
    4,
    Math.max(1, Math.floor(span / ((String(leftTick + last).length + 2) * 8))),
  )
  for (let i = 0; i <= steps; i++) {
    let j = Math.round((last * i) / (steps || 1))
    g +=
      '<text text-anchor="middle" x="' +
      x(j) +
      '" y="' +
      (h - 6) +
      '">' +
      (leftTick + j) +
      '</text>'
  }
  for (const i of indices) {
    let d = 'M' + x(0) + ' ' + y(valueAt(windowFrames[0], i))
    for (let j = 1; j <= last; j++)
      d += 'H' + x(j) + 'V' + y(valueAt(windowFrames[j], i))
    g +=
      '<path d="' +
      d +
      '" stroke="' +
      tone(i) +
      '" stroke-width="1.7" fill="none" stroke-linejoin="round"/>'
  }
  if (pos >= offset && pos <= offset + visible) {
    g +=
      '<path d="M' +
      x(pos - offset) +
      ' 8V' +
      bottom +
      '" stroke="#efcc90" stroke-width="1.2" stroke-dasharray="4 3"/>'
    for (const i of indices)
      g +=
        '<circle cx="' +
        x(pos - offset) +
        '" cy="' +
        y(valueAt(frames[pos], i)) +
        '" r="4" stroke="#19212b" stroke-width="1.4" fill="' +
        tone(i) +
        '"/>'
  }
  box.innerHTML = g + '</svg>'
}
function ratio(e) {
  return Math.max(
    0,
    Math.min(1, (e.clientX - box.getBoundingClientRect().left - inset) / span),
  )
}
function zoom(factor, r = 0.5) {
  if (!visible || table) return
  const next = Math.min(
    frames.length - 1,
    Math.max(2, Math.round(visible * factor)),
  )
  if (next === visible) return
  const anchor = leftTick + r * visible
  width = next
  following = playing && following && first + pos === leftTick + visible
  leftTick = anchor - r * next
  plot()
}
on('in', () => zoom(0.67))
on('out', () => zoom(1.5))
on('follow', () => {
  resetChart()
  plot()
})
function pan(tick) {
  if (visible >= frames.length - 1) return
  following = false
  leftTick = clampLeft(tick)
  plot()
}
box.addEventListener(
  'wheel',
  (e) => {
    if (table || !visible || span <= 0) return
    e.preventDefault()
    const delta = e.deltaMode === 1 ? 16 : 1
    if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      pan(leftTick + ((e.deltaX || e.deltaY) * delta * visible) / span)
    } else if (e.deltaY) {
      const scale = Math.min(
        0.6,
        Math.max(0.2, Math.abs(e.deltaY) * delta * 0.003),
      )
      zoom(Math.exp(Math.sign(e.deltaY) * scale), ratio(e))
    }
  },
  { passive: false },
)
box.onpointerdown = (e) => {
  if (table || !visible || e.button !== 0 || span <= 0 || drag) return
  drag = { id: e.pointerId, start: e.clientX, left: leftTick, moved: false }
  box.setPointerCapture(e.pointerId)
}
box.onpointermove = (e) => {
  if (drag?.id !== e.pointerId) return
  const dx = e.clientX - drag.start
  if (!drag.moved && Math.abs(dx) < 4) return
  drag.moved = true
  box.classList.add('panning')
  pan(drag.left - (dx * visible) / span)
}
box.onpointerup = (e) => {
  if (drag?.id !== e.pointerId) return
  if (!drag.moved) go(leftTick - first + Math.round(ratio(e) * visible), false)
}
box.onlostpointercapture = () => {
  drag = null
  box.classList.remove('panning')
}
new ResizeObserver(plot).observe(box)
document.body.inert = true
openLibrary().catch(() => {
  // Storage may be disabled. Keep legacy projects readable and warn on writes.
  let legacy
  try { legacy = JSON.parse(localStorage.getItem('hlt.playground.1')) } catch {}
  failed.add('')
  saveStatus()
  return { projects: legacy?.projects || {}, current: legacy?.current,
    save: async () => { throw Error() } }
}).then((library) => {
  store = library
  const name = store.current
  load(name && (store.projects[name] || demos[name]) ? name : '双路汇流')
  document.body.inert = false
})

// Keep layout preferences separate from the portable HLT project.
const workspace = document.querySelector('main')!
const sizesKey = 'hlt.playground.layout.1'
let preferences = {}
try {
  preferences = JSON.parse(localStorage.getItem(sizesKey)) || {}
} catch {}
const clampSize = (v, lo, hi) => Math.max(lo, Math.min(hi, v))
const handles = [...workspace.querySelectorAll('.split')]
function paneKey(handle) {
  return handle.dataset.pane === 'right' && innerWidth <= 740
    ? 'bottom'
    : handle.dataset.pane
}
function arrange() {
  const w = workspace.clientWidth,
    h = workspace.clientHeight
  const desktop = innerWidth > 1000
  const leftShown = desktop && !document.body.classList.contains('hide-left')
  const rightShown =
    innerWidth > 740 && !document.body.classList.contains('hide-right')
  const minEditor = 280
  const leftMax = desktop ? w - minEditor - (rightShown ? 320 : 0) : w - 24
  const left = clampSize(
    preferences.left ?? clampSize(innerWidth * 0.17, 184, 286),
    174,
    leftMax,
  )
  const rightMax = w - minEditor - (leftShown ? left : 0)
  const right = clampSize(
    preferences.right ?? clampSize(innerWidth * 0.33, 355, 720),
    320,
    rightMax,
  )
  const bottom = clampSize(
    preferences.bottom ?? h * 0.46,
    Math.min(220, h * 0.5),
    h - 140,
  )
  const projectsMax = Math.max(40, h - 166)
  const projects = clampSize(preferences.projects ?? 0, 40, projectsMax)
  const set = (name, value) =>
    workspace.style.setProperty('--' + name, value + 'px')
  set('files-width', left)
  set('nodes-width', right)
  set('nodes-height', bottom)
  if (preferences.projects != null) {
    set('projects-height', projects)
    set('projects-max', projectsMax)
  } else {
    workspace.style.removeProperty('--projects-height')
    workspace.style.removeProperty('--projects-max')
  }
  const bounds = {
    left: [174, left, w - minEditor - (rightShown ? right : 0)],
    right: [320, right, rightMax],
    bottom: [Math.min(220, h * 0.5), bottom, h - 140],
    projects: [40, $('projects').offsetHeight, projectsMax],
  }
  if (!desktop) bounds.left[2] = leftMax
  for (const handle of handles) {
    const key = paneKey(handle)
    handle.setAttribute(
      'aria-orientation',
      ['projects', 'bottom'].includes(key) ? 'horizontal' : 'vertical',
    )
    ;['min', 'now', 'max'].forEach((label, i) =>
      handle.setAttribute(
        'aria-value' + label,
        String(Math.round(bounds[key][i])),
      ),
    )
  }
}
function rememberLayout() {
  try {
    localStorage.setItem(sizesKey, JSON.stringify(preferences))
  } catch {}
}
for (const handle of handles) {
  const value = (label) => Number(handle.getAttribute('aria-value' + label))
  function adjust(key, size) {
    preferences[key] = clampSize(size, value('min'), value('max'))
    arrange()
  }
  let grab = null
  handle.onpointerdown = (e) => {
    if (
      e.button !== 0 ||
      !e.isPrimary ||
      document.body.classList.contains('sizing')
    )
      return
    e.preventDefault()
    arrange()
    const key = paneKey(handle)
    const horizontal = handle.getAttribute('aria-orientation') === 'horizontal'
    grab = {
      id: e.pointerId,
      key,
      axis: horizontal ? 'clientY' : 'clientX',
      size: value('now'),
      x: e.clientX,
      y: e.clientY,
    }
    handle.setPointerCapture(e.pointerId)
    handle.classList.add('moving')
    document.body.style.setProperty(
      '--resize-cursor',
      horizontal ? 'row-resize' : 'col-resize',
    )
    document.body.classList.add('sizing')
  }
  handle.onpointermove = (e) => {
    if (!grab || e.pointerId !== grab.id) return
    const diff =
      grab.axis === 'clientY' ? e.clientY - grab.y : e.clientX - grab.x
    adjust(grab.key, grab.size + (grab.key === 'left' ? diff : -diff))
  }
  function finish() {
    if (!grab) return
    const id = grab.id
    grab = null
    if (handle.hasPointerCapture(id)) handle.releasePointerCapture(id)
    handle.classList.remove('moving')
    document.body.classList.remove('sizing')
    rememberLayout()
  }
  handle.onpointerup =
    handle.onpointercancel =
    handle.onlostpointercapture =
      finish
  window.addEventListener('blur', finish)
  handle.ondblclick = () => {
    delete preferences[paneKey(handle)]
    arrange()
    rememberLayout()
  }
  handle.onkeydown = (e) => {
    const horizontal = handle.getAttribute('aria-orientation') === 'horizontal'
    const keys = horizontal
      ? ['ArrowUp', 'ArrowDown']
      : ['ArrowLeft', 'ArrowRight']
    if (!keys.includes(e.key)) return
    e.preventDefault()
    const key = paneKey(handle)
    adjust(
      key,
      value('now') +
        (keys[0] === e.key ? -1 : 1) *
          (key === 'left' ? 1 : -1) *
          (e.shiftKey ? 40 : 10),
    )
    rememberLayout()
  }
}
arrange()
window.addEventListener('resize', arrange)
for (const id of ['left', 'right']) $(id).addEventListener('click', arrange)
new ResizeObserver(arrange).observe($('projects'))
