import { assistance, symbols } from './assistance'
import { indentUnit, bracketMatching } from '@codemirror/language'
import { Prec, Compartment, RangeSet, EditorState, StateEffect, StateField } from '@codemirror/state'
import {
  EditorView,
  Decoration,
  keymap,
  lineNumbers,
  gutterLineClass,
  GutterMarker,
  highlightActiveLine,
  highlightActiveLineGutter,
  drawSelection,
  ViewPlugin,
} from '@codemirror/view'
import { history, historyKeymap, defaultKeymap, indentWithTab } from '@codemirror/commands'
import { searchKeymap } from '@codemirror/search'

const spaces = new Compartment()
function indentation(n: number) {
  return [indentUnit.of(' '.repeat(n)), EditorState.tabSize.of(n)]
}
export function configureIndent(view: EditorView, n: number) {
  view.dispatch({ effects: spaces.reconfigure(indentation(n)) })
}
export const execution = StateEffect.define<number[]>()
const breakpoint = StateEffect.define<number>()
export const stops = StateField.define<number[]>({
  create: () => [],
  update(old, tr) {
    let lines = old
    if (tr.docChanged)
      lines = [
        ...new Set(
          lines.map(
            (i) => tr.newDoc.lineAt(tr.changes.mapPos(tr.startState.doc.line(i).from, 1)).number,
          ),
        ),
      ]
    for (const effect of tr.effects)
      if (effect.is(breakpoint)) {
        lines = lines.includes(effect.value)
          ? lines.filter((i) => i !== effect.value)
          : [...lines, effect.value]
      }
    return lines
  },
})
const running = StateField.define<number[]>({
  create: () => [],
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(execution)) return effect.value
    return tr.docChanged ? [] : value
  },
})
const paint = EditorView.decorations.compute([running, stops, 'doc'], (s) => {
  const lines = s.field(running),
    marks = s.field(stops)
  return Decoration.set(
    [...new Set([...lines, ...marks])]
      .filter((n) => n <= s.doc.lines)
      .map((n) =>
        Decoration.line({
          class: [lines.includes(n) ? 'current' : '', marks.includes(n) ? 'break' : ''].join(' '),
        }).range(s.doc.line(n).from),
      ),
    true,
  )
})
// Handle pairs at the editor boundary so IME composition stays native.
const pairKeys = EditorView.domEventHandlers({
  keydown(e, v) {
    if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing || v.composing || v.state.readOnly)
      return false
    const s = v.state,
      { from, to } = s.selection.main
    if (s.selection.ranges.length !== 1) return false
    const k = e.key,
      next = s.sliceDoc(from, from + 1)
    if (from === to && (k === ')' || k === ']') && next === k) {
      v.dispatch({ selection: { anchor: from + 1 }, scrollIntoView: true })
      return true
    }
    if (/#|\/\//.test(s.sliceDoc(s.doc.lineAt(from).from, from))) return false
    if (
      k === 'Backspace' &&
      from === to &&
      from > 0 &&
      ['()', '[]'].includes(s.sliceDoc(from - 1, from + 1))
    ) {
      v.dispatch({
        changes: { from: from - 1, to: from + 1 },
        selection: { anchor: from - 1 },
        userEvent: 'delete.backward',
        scrollIntoView: true,
      })
      return true
    }
    if (k !== '(' && k !== '[') return false
    v.dispatch({
      changes: { from, to, insert: k + s.sliceDoc(from, to) + (k === '(' ? ')' : ']') },
      selection: { anchor: from + 1, head: to + 1 },
      userEvent: 'input.type',
      scrollIntoView: true,
    })
    return true
  },
})
function symbolAt(v: EditorView) {
  const { doc, selection } = v.state
  if (!v.hasFocus || !selection.main.empty || v.composing) return ''
  const pos = selection.main.head,
    line = doc.lineAt(pos)
  for (const m of line.text.split(/#|\/\//)[0].matchAll(/[\p{L}_][\p{L}\p{N}_]*/gu)) {
    const start = line.from + m.index!
    if (start <= pos && pos <= start + m[0].length) return m[0]
  }
  return ''
}
function highlight(v: EditorView) {
  const marks = []
  const symbol = symbolAt(v)
  const defs = v.state.field(symbols)
  for (const { from, to } of v.visibleRanges) {
    const text = v.state.sliceDoc(from, to)
    for (const m of text.matchAll(/#.*|\/\/.*|[\p{L}_][\p{L}\p{N}_]*|[0-9]+|[=,()[\]]/gu)) {
      const word = m[0],
        pos = from + m.index!
      const kind =
        word.startsWith('#') || word.startsWith('/')
          ? 'comment'
          : word === 'NEXT'
            ? 'next'
            : word === 'DEC'
              ? 'dec'
              : word === 'start'
                ? 'gold'
                : /^(HALT|FORK)$/.test(word)
                  ? 'control'
                  : /^(INC|USE)$/.test(word)
                    ? 'blue'
                    : /^\d/.test(word)
                      ? 'number'
                      : defs.get(word)?.kind === 'variable'
                        ? 'node'
                        : /^[=,()[\]]$/.test(word)
                          ? 'punct'
                          : ''
      const match = word === symbol && !/^(HALT|NEXT|DEC|INC|FORK|USE)$/.test(word)
      if (kind || match)
        marks.push(
          Decoration.mark({
            class: (kind ? 'tok-' + kind : '') + (match ? ' symbol-match' : ''),
          }).range(pos, pos + word.length),
        )
    }
  }
  return Decoration.set(marks)
}
const tokens = ViewPlugin.define(
  (view) => ({
    decorations: highlight(view),
    update(u: import('@codemirror/view').ViewUpdate) {
      if (u.docChanged || u.viewportChanged || u.selectionSet || u.focusChanged)
        this.decorations = highlight(u.view)
    },
  }),
  { decorations: (v) => v.decorations },
)
class GivenLine extends GutterMarker {
  elementClass = 'given-number'
}

function protectHeader(header: string) {
  if (!header) return []
  const marker = new GivenLine()
  const given = Decoration.line({ class: 'given', attributes: { title: '题目提供' } })
  const starts = Array.from(header.matchAll(/^.+/gm), m => m.index!)
  return [
    // Reject the selection change together with the edit, including insertions at offset zero.
    EditorState.transactionFilter.of(tr => {
      if (!tr.docChanged) return tr
      let blocked = false
      tr.changes.iterChangedRanges(from => {
        if (from < header.length) blocked = true
      })
      return blocked ? [] : tr
    }),
    gutterLineClass.of(RangeSet.of(starts.map(pos => marker.range(pos)))),
    EditorView.decorations.of(Decoration.set(starts.map(pos => given.range(pos)))),
  ]
}

export function editorState(doc: string, changed: (s: string) => void, locked = 0, readOnly = false) {
  return EditorState.create({
    doc,
    selection: { anchor: locked },
    extensions: [
      EditorState.readOnly.of(readOnly),
      EditorView.editable.of(!readOnly),
      readOnly ? EditorState.changeFilter.of(() => false) : [],
      protectHeader(doc.slice(0, locked)),
      spaces.of(indentation(4)),
      history(),
      // Handle empty pairs before the default Backspace keymap.
      Prec.highest(pairKeys),
      assistance,
      bracketMatching(),
      highlightActiveLine(),
      highlightActiveLineGutter(),
      drawSelection(),
      running,
      stops,
      paint,
      tokens,
      lineNumbers(),
      keymap.of([
        ...historyKeymap,
        ...searchKeymap,
        {
          key: 'Enter',
          run: (v) => {
            const s = v.state,
              pos = s.selection.main.from
            const indent = s.sliceDoc(s.doc.lineAt(pos).from, pos).match(/^\s*/)?.[0] ?? ''
            v.dispatch(s.replaceSelection('\n' + indent), { scrollIntoView: true })
            return true
          },
        },
        {
          key: 'Tab',
          run: (v) => {
            if (v.state.selection.ranges.some((r) => !r.empty)) return false
            v.dispatch(v.state.replaceSelection(v.state.facet(indentUnit)), {
              scrollIntoView: true,
            })
            return true
          },
        },
        ...defaultKeymap,
        indentWithTab,
      ]),
      EditorView.updateListener.of((u) => {
        if (u.docChanged) changed(u.state.doc.toString())
      }),
    ],
  })
}
