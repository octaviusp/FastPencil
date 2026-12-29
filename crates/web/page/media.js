// @ts-check
// The pictures of a design on the GPU: stills no larger than they are shown, and GIFs and videos
// that play while they are in view, as `crates/app/src/play.rs` and `images.rs` do.

/**
 * @typedef {import('./stage.js').Stage} Stage
 * @typedef {import('./stage.js').Picture} Picture
 * @typedef {{ url: string, type: string }} Source
 * @typedef {{ side: number, stop: () => void, begun: boolean }} Player
 */

/** How many play at once: more than that is a wall of screens, and nobody looks at all of it. */
const MOST = 8
/** The largest side a picture is decoded at. */
const LARGEST = 4096

/** The longer side to decode a picture at that shows so large: in steps, so that a zoom under way does not decode at every size. */
function stepped(/** @type {number} */ side) {
  const shown = Math.min(Math.max(side, 128), LARGEST)
  return shown <= 1024 ? 2 ** Math.ceil(Math.log2(shown)) : Math.ceil(shown / 512) * 512
}

/** An image as large as its longer side may be, its alpha multiplied in. */
async function decode(/** @type {ImageBitmapSource} */ from, /** @type {number} */ side) {
  const whole = await createImageBitmap(from, { premultiplyAlpha: 'premultiply' })
  const longer = Math.max(whole.width, whole.height)
  if (longer <= side) return whole
  const small = await createImageBitmap(whole, {
    resizeWidth: Math.max(1, Math.round((whole.width * side) / longer)),
    resizeHeight: Math.max(1, Math.round((whole.height * side) / longer)),
    resizeQuality: 'high',
    premultiplyAlpha: 'premultiply',
  })
  whole.close()
  return small
}

export class Media {
  /**
   * @param {Stage} stage
   * @param {() => void} wake told when a picture is ready to be seen
   */
  constructor(stage, wake) {
    this.stage = stage
    this.wake = wake
    /** Where each picture of the design comes from. @type {Map<string, Source>} */
    this.sources = new Map()
    /** Those on the GPU. @type {Map<string, Picture>} */
    this.pictures = new Map()
    /** The side each was last asked for at. @type {Map<string, number>} */
    this.asked = new Map()
    /** @type {Map<string, Promise<Blob>>} */
    this.files = new Map()
    /** @type {Map<string, Player>} */
    this.players = new Map()
    /** How many are on their way. */
    this.waits = 0
    /** Those that did not come, by name. @type {Set<string>} */
    this.missing = new Set()
    this.closed = false
  }

  get = (/** @type {string} */ name) => this.pictures.get(name)

  /** Takes the pictures of emoji a page brings. */
  emoji(/** @type {Map<string, Uint8Array<ArrayBuffer>>} */ emoji) {
    for (const [name, png] of emoji) {
      if (this.files.has(name)) continue
      this.files.set(name, Promise.resolve(new Blob([png], { type: 'image/png' })))
      this.load(name, LARGEST)
    }
  }

  /** The bytes of a picture, asked for once. */
  file(/** @type {string} */ name, /** @type {Source | undefined} */ source) {
    const known = this.files.get(name)
    if (known) return known
    const file = source
      ? fetch(source.url).then((answer) => {
          if (!answer.ok) throw new Error(`${answer.status}`)
          return answer.blob()
        })
      : Promise.reject(new Error('not in this version'))
    this.files.set(name, file)
    return file
  }

  /** Runs what makes a picture, which may fail and may come late. */
  async bring(/** @type {string} */ name, /** @type {() => Promise<void>} */ make) {
    this.waits++
    try {
      await make()
      this.missing.delete(name)
    } catch {
      // Its place keeps the color of what is not there. A new version, or another visit, asks again.
      if (!this.closed) this.missing.add(name)
      this.files.delete(name)
    }
    this.waits--
    if (!this.closed) this.wake()
  }

  load(/** @type {string} */ name, /** @type {number} */ side) {
    if ((this.asked.get(name) ?? 0) >= side) return
    this.asked.set(name, side)
    const { stage } = this
    void this.bring(name, async () => {
      const image = await decode(await this.file(name, this.sources.get(name)), side)
      // One that comes late does not take the place of a larger one, nor of one that plays.
      if (!this.closed && stage === this.stage && this.asked.get(name) === side && !this.players.get(name)?.begun) this.put(name, image, true)
      image.close()
    })
  }

  put(/** @type {string} */ name, /** @type {ImageBitmap | HTMLVideoElement} */ image, /** @type {boolean} */ still) {
    const [width, height] = image instanceof HTMLVideoElement ? [image.videoWidth, image.videoHeight] : [image.width, image.height]
    if (!width || !height || Math.max(width, height) > this.stage.largest) return
    let picture = this.pictures.get(name)
    if (still || picture?.width !== width || picture.height !== height || picture.still) {
      if (picture) this.stage.gl.deleteTexture(picture.texture)
      picture = { ...this.stage.picture(width, height, still), still }
      this.pictures.set(name, picture)
    }
    this.stage.paint(picture, image, still)
  }

  /**
   * Asks for what is in view at the size it shows, and plays what moves.
   * @param {import('./stage.js').Scene} scene
   * @param {number[]} seen the part of the page in view
   * @param {number} zoom pixels per unit
   */
  want(scene, [x0, y0, x1, y1], zoom, /** @type {boolean} */ calm) {
    /** @type {[string, number][]} */
    const playing = []
    scene.images.forEach((name, at) => {
      const { side, places } = scene.shown[at]
      const source = this.sources.get(name)
      if (!source || !places.some(([left, top, right, bottom]) => left < x1 && right > x0 && top < y1 && bottom > y0)) return
      const pixels = stepped(side * zoom)
      const film = source.type.startsWith('video/')
      if (!calm && (film || source.type === 'image/gif' || source.type === 'image/webp')) playing.push([name, pixels])
      if (film) {
        if (calm) this.poster(name, source)
      } else if (!this.players.get(name)?.begun) this.load(name, pixels)
    })
    playing.sort(([, a], [, b]) => b - a).splice(MOST)
    for (const [name, player] of this.players) if (!playing.some(([known]) => known === name)) this.end(name, player)
    for (const [name] of playing) {
      const source = this.sources.get(name)
      if (source && !this.players.has(name)) this.play(name, source)
    }
  }

  end(/** @type {string} */ name, /** @type {Player} */ player) {
    player.stop()
    this.players.delete(name)
  }

  /** Stops all that plays: nobody sees it. */
  rest() {
    for (const [name, player] of this.players) this.end(name, player)
  }

  /** The first picture of a video, for who asks for less motion. */
  poster(/** @type {string} */ name, /** @type {Source} */ source) {
    if (this.asked.has(name)) return
    this.asked.set(name, LARGEST)
    void this.bring(name, async () => {
      const video = film(source.url)
      try {
        await new Promise((done, fail) => {
          video.onloadeddata = done
          video.onerror = fail
          setTimeout(fail, 10000)
          video.load()
        })
        if (!this.closed) this.put(name, video, false)
      } finally {
        silence(video)
      }
    })
  }

  play(/** @type {string} */ name, /** @type {Source} */ source) {
    /** @type {Player} */
    const player = { side: 0, begun: false, stop: () => {} }
    this.players.set(name, player)
    if (source.type.startsWith('video/')) this.video(name, source, player)
    else void this.frames(name, source, player)
  }

  video(/** @type {string} */ name, /** @type {Source} */ source, /** @type {Player} */ player) {
    const video = film(source.url)
    let next = 0
    const show = () => {
      if (this.players.get(name) !== player) return
      if (video.readyState >= 2) {
        this.put(name, video, false)
        player.begun = true
        this.wake()
      }
      next = 'requestVideoFrameCallback' in video ? video.requestVideoFrameCallback(show) : requestAnimationFrame(show)
    }
    video.onloadeddata = () => {
      this.missing.delete(name)
      show()
      // One that may not play still shows its first picture.
      video.play().catch(() => {})
    }
    video.onerror = () => {
      this.missing.add(name)
      this.wake()
    }
    player.stop = () => {
      if ('cancelVideoFrameCallback' in video) video.cancelVideoFrameCallback(next)
      else cancelAnimationFrame(next)
      silence(video)
    }
    video.load()
  }

  /** The frames of a GIF or a WebP, where the browser gives them; its first one shows until then. */
  async frames(/** @type {string} */ name, /** @type {Source} */ source, /** @type {Player} */ player) {
    const { ImageDecoder } = /** @type {any} */ (globalThis)
    if (!ImageDecoder) return
    let timer = 0
    let over = false
    /** @type {any} */
    let decoder
    player.stop = () => {
      over = true
      clearTimeout(timer)
      decoder?.close()
    }
    try {
      const file = await this.file(name, source)
      if (over) return
      decoder = new ImageDecoder({ type: source.type, data: await file.arrayBuffer() })
      await Promise.all([decoder.completed, decoder.tracks.ready])
      const count = decoder.tracks.selectedTrack?.frameCount ?? 1
      if (count < 2) return
      let due = performance.now()
      for (let at = 0; !over; at = (at + 1) % count) {
        const { image } = await decoder.decode({ frameIndex: at })
        // Players show frames of less than 20 ms for 100, as browsers do.
        const stays = (image.duration ?? 0) / 1000
        const bitmap = await decode(image, Math.max(this.asked.get(name) ?? 1024, 128))
        image.close()
        await new Promise((done) => (timer = window.setTimeout(done, due - performance.now())))
        if (!over) {
          player.begun = true
          this.put(name, bitmap, false)
          this.wake()
        }
        bitmap.close()
        // One that cannot keep up goes slower, and does not run after the time it lost.
        due = Math.max(due + (stays < 20 ? 100 : stays), performance.now())
      }
    } catch {
      // It stays as its first frame, which the still has shown.
    }
  }

  /** Keeps the pictures a new version still has, and lets go of the rest. */
  keep(/** @type {Map<string, Source>} */ sources, /** @type {Set<string>} */ used) {
    this.sources = sources
    for (const name of this.missing) this.asked.delete(name)
    for (const [name, picture] of this.pictures) {
      if (used.has(name)) continue
      this.stage.gl.deleteTexture(picture.texture)
      this.pictures.delete(name)
      this.asked.delete(name)
      this.files.delete(name)
    }
  }

  /** All that was on the GPU is gone; the files are still here. */
  again() {
    this.rest()
    this.pictures.clear()
    this.asked.clear()
    for (const name of this.files.keys()) if (name.startsWith('emoji/')) this.load(name, LARGEST)
  }

  close() {
    this.closed = true
    this.rest()
    for (const { texture } of this.pictures.values()) this.stage.gl.deleteTexture(texture)
    this.pictures.clear()
  }
}

function film(/** @type {string} */ url) {
  const video = document.createElement('video')
  Object.assign(video, { muted: true, loop: true, playsInline: true, preload: 'auto', src: url })
  return video
}

function silence(/** @type {HTMLVideoElement} */ video) {
  video.onloadeddata = video.onerror = null
  video.pause()
  video.removeAttribute('src')
  video.load()
}
