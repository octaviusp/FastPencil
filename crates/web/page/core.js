// @ts-check
// What is worked out in Rust, `src/lib.rs`: packs taken apart, and where what moves is by now.

/**
 * What a program is, as a pack says it.
 * @typedef {{ name: string, source: string, numbers: string[], toy: boolean, content: boolean, behind: boolean, time: boolean, pointer: boolean }} Program
 * Primitives that are not drawn in one go with those around them; `place` is what they cover.
 * @typedef {{ from: number, to: number, pose: number, blend: boolean, place: number[], what: 'program' | 'blend' | 'behind' | 'layer', program?: number | null, blur?: number, own?: boolean, on?: number, apart?: boolean, onlyBlur?: boolean }} Cut
 * The layers of a page: lists that go together by place.
 * @typedef {{ name: string[], id: string[], kind: string[], parent: number[], end: number[], hidden: number[], box: number[] }} Layers
 * @typedef {{ name: string, id: string, background: number[], images: string[], pictures: number[], programs: Program[], cuts: Cut[], layers: Layers }} Head
 */

/** Words of a primitive, a clip and a pose: `lib.rs` tests that they are these. */
export const PRIM = 24
export const CLIP = 20
export const POSE = 44

/** @type {any} */
let rust

/** Made ready once; whoever asks waits for the same. @type {Promise<void> | undefined} */
let starting

export function start() {
  return (starting ??= begin())
}

async function begin() {
  const page = { seconds: () => performance.now() / 1000 }
  const from = fetch(new URL('core.wasm', import.meta.url))
  const { instance } = await WebAssembly.instantiateStreaming(from, { page })
  rust = instance.exports
}

/** @param {Uint8Array} bytes */
function give(bytes) {
  const at = rust.room(bytes.length) >>> 0
  new Uint8Array(rust.memory.buffer, at, bytes.length).set(bytes)
}

/** The same number for the same text, and as good as never for another. */
function sum(/** @type {string} */ text, /** @type {number} */ from) {
  for (let at = 0; at < text.length; at++) from = Math.imul(from ^ text.charCodeAt(at), 0x01000193)
  return from
}

export class Damaged extends Error {}

/** A page that is open: its layers, and what moves on it. */
export class Page {
  /** @param {ArrayBuffer} bytes a pack, its gzip undone */
  constructor(bytes) {
    give(new Uint8Array(bytes))
    this.at = rust.open()
    if (this.at < 0) throw new Damaged('The page arrived damaged')
    try {
      const { head, pictures } = this.parts()
      /** @type {Head} */
      this.head = JSON.parse(new TextDecoder().decode(head))
      let from = 0
      /** The pictures of emoji, by the name the page has for them. */
      this.emoji = new Map(this.head.pictures.flatMap((length, at) => (length ? [[this.head.images[at], pictures.slice(from, (from += length))]] : [])))
    } catch (error) {
      this.close()
      throw error instanceof SyntaxError ? new Damaged('The page arrived damaged') : error
    }
  }

  /** Views of memory that hold until Rust is called again. */
  parts() {
    const { buffer } = rust.memory
    const at = rust.tell(this.at) >>> 0
    const [head, headLength, pictures, picturesLength, prims, primCount, clips, clipCount, words, wordCount, poses, poseCount, time] = new Uint32Array(buffer, at, 13)
    return {
      head: new Uint8Array(buffer, head, headLength),
      pictures: new Uint8Array(buffer, pictures, picturesLength),
      prims: new Uint32Array(buffer, prims, primCount * PRIM),
      clips: new Uint32Array(buffer, clips, clipCount * CLIP),
      words: new Uint32Array(buffer, words, wordCount),
      poses: new Float32Array(buffer, poses, poseCount * POSE),
      time: new Float32Array(Uint32Array.of(time).buffer)[0],
    }
  }

  /** Begins to live, or goes on as the version `before` did. */
  live(/** @type {Page | undefined} */ before) {
    const names = new Int32Array(this.head.layers.id.length * 2)
    this.head.layers.id.forEach((id, at) => {
      names[at * 2] = sum(id, 0x811c9dc5 | 0)
      names[at * 2 + 1] = sum(id, 0x2f0b4c47)
    })
    give(new Uint8Array(names.buffer))
    rust.live(this.at, before?.at ?? -1)
    this.moves = this.parts().poses.length > POSE
  }

  /** Lets go of what the GPU has by now. */
  lighten() {
    rust.lighten(this.at)
  }

  /**
   * Goes to this moment; whether more changes by itself.
   * @param {{ x: number, y: number } | null} pointer on the page
   * @param {number[]} seen the part of the page in view
   */
  step(pointer, /** @type {boolean} */ pressed, seen, /** @type {boolean} */ programs, /** @type {boolean} */ calm) {
    const [x0, y0, x1, y1] = seen
    return rust.step(this.at, pointer?.x ?? NaN, pointer?.y ?? NaN, +pressed, x0, y0, x1, y1, +programs, +calm) === 1
  }

  /** Plays what is in a layer, or on all of the page, from its beginning. */
  replay(layer = -1) {
    rust.replay(this.at, layer)
  }

  close() {
    rust.close(this.at)
  }
}

/** Whether a program came with FastPencil. */
export function isOurs(/** @type {string} */ source) {
  give(new TextEncoder().encode(source))
  return rust.ours() === 1
}
