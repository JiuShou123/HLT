import {
  autocompletion,
  acceptCompletion,
  completionStatus,
  type CompletionContext,
  type Completion,
} from '@codemirror/autocomplete'
import { StateField, StateEffect, Prec, type EditorState, type Text } from '@codemirror/state'
import { Decoration, EditorView, keymap } from '@codemirror/view'

export const diagnostic = StateEffect.define<number>()
const errors = StateField.define({
  create: () => Decoration.none,
  update(value, tr) {
    for (const e of tr.effects)
      if (e.is(diagnostic)) {
        const line = e.value
        return line > 0 && line <= tr.newDoc.lines
          ? Decoration.set([
              Decoration.line({ class: 'diagnostic' }).range(tr.newDoc.line(line).from),
            ])
          : Decoration.none
      }
    return tr.docChanged ? Decoration.none : value
  },
  provide: (f) => EditorView.decorations.from(f),
})

const signatures: Record<string, string[]> = {
  INC: ['节点', '下一步'],
  DEC: ['节点', '成功', '失败'],
  FORK: ['分支一', '分支二'],
  USE: ['模块'],
}
const modules: Record<string, string[]> = {
  copy: ['x', 'y', 'k'],
  move: ['x', 'y', 'k'],
  clear: ['x', 'k'],
}
type Definition = { path?: string; pos: number; args?: string[]; kind: string }
const id = /[\p{L}_][\p{L}\p{N}_]*/gu
const declaration = /^\s*([\p{L}_][\p{L}\p{N}_]*)\s*(?:\(([^)]*)\))?\s*=\s*(.*)/u
function index(doc: Text) {
  const defs = new Map<string, Definition>()
  let offset = 0
  for (const line of doc.iterLines()) {
    const d = declaration.exec(line)
    const use = /^\s*USE\(\s*(?:bin\/)?(copy|move|clear)\s*\)/.exec(line)
    const local =
      /^\s*USE\s*\(\s*(?:\.\/|(?!copy\s*\)|move\s*\)|clear\s*\)|bin\/))([^\s)]+)\s*\)/u.exec(line)
    if (local) {
      const label = local[1]
        .split('/')
        .at(-1)!
        .replace(/\.hlt$/, '')
      defs.set(label, { pos: offset + line.indexOf('USE'), kind: 'function', path: local[1] })
    }
    if (line.trimStart().startsWith('@('))
      for (const m of line.split(')')[0].matchAll(id))
        defs.set(m[0], { pos: offset + m.index!, kind: 'variable' })
    if (line.includes('=') && line.split('=')[0].includes(','))
      for (const m of line.split('=')[0].matchAll(id))
        defs.set(m[0], {pos:offset+m.index!,kind:'variable'})
    if (d)
      defs.set(d[1], {
        pos: offset + line.indexOf(d[1]),
        args: d[2]?.split(',').map((x) => x.trim()),
        kind: d[2]
          ? 'function'
          : /^(?:-?\d+\b|\?|(?:INT|MOD|ARRAY|DATA|KEY)\s*\()/.test(d[3])
            ? 'variable'
            : 'label',
      })
    if (use)
      defs.set(use[1], {
        pos: offset + line.indexOf('USE'),
        args: modules[use[1]],
        kind: 'function',
      })
    offset += line.length + 1
  }
  return defs
}
export const symbols = StateField.define({
  create: (s) => index(s.doc),
  update: (v, tr) => (tr.docChanged ? index(tr.newDoc) : v),
})
function before(s: EditorState, pos: number) {
  const line = s.doc.lineAt(pos)
  const prefix = s.sliceDoc(line.from, pos)
  return /#|\/\//.test(prefix) ? null : prefix
}
let repositoryPaths: () => string[] = () => []
export function setRepositoryPaths(get: () => string[]) {
  repositoryPaths = get
}
function complete(c: CompletionContext) {
  const prefix = before(c.state, c.pos)
  if (prefix === null) return null
  const use = /\bUSE\(\s*([~\p{L}\p{N}_/]*)$/u.exec(prefix)
  if (use && use[1].startsWith('~')) {
    const paths = repositoryPaths().filter((p) => p.startsWith(use[1]))
    if (!paths.length || (paths.includes(use[1]) && !c.explicit)) return null
    return {
      from: c.pos - use[1].length,
      options: paths.map((label) => ({ label, type: 'function' })),
    }
  }
  if (use && !c.explicit && Object.hasOwn(modules, use[1].replace(/^bin\//, ''))) return null
  if (use)
    return {
      from: c.pos - use[1].length,
      options: repositoryPaths().map((label) => ({ label: label, type: 'namespace' })),
    }
  const word = c.matchBefore(/[\p{L}\p{N}_]+/u)
  if (
    !c.explicit &&
    (!word || /^\d/.test(word.text) || (!/[=(,]/.test(prefix) && !/^\s*[A-Z]+$/.test(prefix)))
  )
    return null
  const options: Completion[] = ['NEXT', 'HALT', 'start'].map((label) => ({
    label,
    type: 'keyword',
  }))
  for (const [label, args] of Object.entries(signatures))
    options.push({ label, type: 'function', detail: '(' + args.join(', ') + ')' })
  for (const [label, d] of c.state.field(symbols))
    options.push({
      label,
      type: d.kind,
      detail: d.args ? '(' + d.args.join(', ') + ')' : undefined,
    })
  const params = declaration.exec(prefix)?.[2]
  if (params)
    for (const label of params.match(id) ?? [])
      options.unshift({ label, type: 'variable', boost: 10 })
  // Recheck cached suggestions when typing completes an identifier.
  const completeWord = (text: string) => options.some((option) => option.label === text)
  if (!c.explicit && word && completeWord(word.text)) return null
  return {
    from: word?.from ?? c.pos,
    options,
    validFor: (text: string) => /^[\p{L}\p{N}_]*$/u.test(text) && !completeWord(text),
  }
}
function jump(v: EditorView, pos: number) {
  const s = v.state,
    line = s.doc.lineAt(pos)
  const word = [...line.text.split(/#|\/\//)[0].matchAll(id)].find(
    (m) => line.from + m.index! <= pos && pos <= line.from + m.index! + m[0].length,
  )?.[0]
  if (!word) return false
  const definition = s.field(symbols).get(word)
  let dest = definition?.pos
  const params = declaration.exec(line.text)?.[2]
  if (params) {
    const m = [...params.matchAll(id)].find((m) => m[0] === word)
    if (m) dest = line.from + line.text.indexOf('(') + 1 + m.index!
  }
  if (dest === undefined) return false
  if (definition?.path && dest === definition.pos) {
    v.dom.dispatchEvent(new CustomEvent('open-module', { bubbles: true, detail: definition.path }))
    return true
  }
  v.dispatch({
    selection: { anchor: dest },
    effects: EditorView.scrollIntoView(dest, { y: 'center' }),
  })
  return true
}
export const assistance = [
  errors,
  symbols,
  autocompletion({ override: [complete], activateOnTypingDelay: 95, maxRenderedOptions: 24 }),
  Prec.highest(
    keymap.of([
      { key: 'Tab', run: (v) => completionStatus(v.state) === 'active' && acceptCompletion(v) },
      { key: 'F12', run: (v) => jump(v, v.state.selection.main.head) },
    ]),
  ),
  EditorView.domEventHandlers({
    mousedown(e, v) {
      if (!e.ctrlKey && !e.metaKey) return false
      const p = v.posAtCoords(e)
      if (p === null || !jump(v, p)) return false
      e.preventDefault()
      return true
    },
  }),
]
