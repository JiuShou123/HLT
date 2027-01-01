// Project names are immutable. A fresh revision also distinguishes delete/recreate.
const revision = () => crypto.getRandomValues(new Uint32Array(4)).join('-')

export async function openLibrary() {
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const req = indexedDB.open('hlt.playground.projects', 1)
    req.onerror = () => reject(req.error)
    req.onupgradeneeded = () => {
      const db = req.result
      const projects = db.createObjectStore('projects')
      const meta = db.createObjectStore('meta')
      // Migrate once, atomically. Leave the old snapshot intact for older HTML.
      try {
        const old = JSON.parse(localStorage.getItem('hlt.playground.1') || '{}')
        for (const [name, data] of Object.entries(old.projects || {}))
          projects.add({ data, revision: revision() }, name)
        if (old.current) meta.put(old.current, 'current')
      } catch {
        req.transaction!.abort()
      }
    }
    req.onsuccess = () => resolve(req.result)
  })
  const projects = Object.create(null)
  const handles = new Map()
  const tx = db.transaction(['projects', 'meta'])
  const current = tx.objectStore('meta').get('current')
  const cursor = tx.objectStore('projects').openCursor()
  cursor.onsuccess = () => {
    const row = cursor.result
    if (!row) return
    projects[String(row.key)] = row.value.data
    handles.set(row.key, { name: row.key, revision: row.value.revision })
    row.continue()
  }
  await new Promise<void>((resolve, reject) => {
    tx.oncomplete = () => resolve()
    tx.onabort = () => reject(tx.error)
  })

  // Serialize this tab's writes so a queued keystroke follows a conflict copy.
  // IndexedDB serializes the read/compare/write transaction across tabs.
  let tail = Promise.resolve()
  function save(name, value) {
    if (!handles.has(name)) handles.set(name, { name, revision: undefined })
    const handle = handles.get(name)
    const data = structuredClone(value)
    if (!data) handles.delete(name)
    const task = tail.then(() => new Promise<string>((resolve, reject) => {
      const tx = db.transaction(['projects', 'meta'], 'readwrite')
      const table = tx.objectStore('projects')
      const read = table.get(handle.name)
      let target = handle.name
      const next = revision()
      read.onsuccess = () => {
        const conflict = read.result?.revision !== handle.revision
        if (!data) {
          if (conflict) tx.abort()
          else table.delete(target)
          return
        }
        if (conflict) target += ' (冲突副本 ' + next.slice(0, 10) + ')'
        const record = { revision: next, data }
        if (conflict) table.add(record, target)
        else table.put(record, target)
        tx.objectStore('meta').put(target, 'current')
      }
      tx.onabort = () => reject(tx.error || Error('工程已在其他页面修改'))
      tx.oncomplete = () => {
        if (data) {
          if (target !== handle.name && handles.get(handle.name) === handle) {
            handles.delete(handle.name)
            handles.set(target, handle)
          }
          handle.name = target
          handle.revision = next
        }
        resolve(target)
      }
    }))
    tail = task.then(() => {}, () => {})
    return task
  }
  return { projects, current: current.result, save }
}
