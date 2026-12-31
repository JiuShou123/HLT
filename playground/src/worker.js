let api
const decoder = new TextDecoder()
function advance() {
  const size = api.advance()
  const data = JSON.parse(
    decoder.decode(new Uint8Array(api.memory.buffer, api.result(), size)),
  )
  if (data.error) throw Error(data.error)
  return data
}
onmessage = async ({ data }) => {
  try {
    if (data) {
      const bytes = Uint8Array.from(atob('WASM_DATA'), (c) => c.charCodeAt(0))
      api = (await WebAssembly.instantiate(bytes)).instance.exports
      const input = new TextEncoder().encode(JSON.stringify(data))
      const ptr = api.alloc(input.length)
      new Uint8Array(api.memory.buffer, ptr, input.length).set(input)
    }
    // A fresh Wasm instance returns tick 0. Subsequent requests commit one tick.
    postMessage({ frame: advance() })
  } catch (e) {
    postMessage({ error: e.message })
  }
}
