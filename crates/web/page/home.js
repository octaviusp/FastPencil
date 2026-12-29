// @ts-check
// All the designs, by the folder they come from, each with a picture of its first page.

import { signIn } from './app.js'
import { ago, ask, button, copy, icon, make, many, Refused, say, wordmark, words } from './kit.js'

/**
 * @typedef {{ id: string, name: string, folder: string, version: number, updated: number, by: string, author?: string }} Design
 * @typedef {{ version: number, pack: string, blob: Blob | null }} Kept
 * @typedef {{ card: HTMLElement, frame: HTMLElement, when: HTMLTimeElement, by: HTMLElement, name: HTMLElement, design: Design, drawn: number, url?: string, wanted?: boolean }} Card
 */

/** The size of a picture, in pixels: a card on a screen of two pixels to a point. */
const [WIDE, HIGH] = [640, 360]
/** How often the list is asked for while somebody looks at it. */
const EVERY = 20000

export class Home {
  /** @type {import('./stage.js').Stage | undefined} */ stage
  /** What shows while there is no design. @type {HTMLElement | undefined} */ empty
  closed = false
  busy = false

  /** @param {HTMLElement} place @param {import('./app.js').Me} me @param {Design[]} designs */
  constructor(place, me, designs) {
    document.title = 'FastPencil'
    /** @type {Map<string, Card>} */
    this.cards = new Map()
    /** The cards in view whose picture is not of their version, the ones seen first first. @type {Card[]} */
    this.line = []
    this.me = me
    this.list = make('div', { className: 'folders' })
    this.count = make('p', { className: 'count' })
    const leave = async () => {
      try {
        await ask('/api/logout', { method: 'POST' })
        // What this key could see does not stay behind.
        indexedDB.deleteDatabase(STORE)
        signIn()
      } catch (error) {
        say(words(error))
      }
    }
    place.append(
      make('main', { className: 'home' },
        make('header', null, wordmark(), // Whoever reaches an open server is in: there is nobody to sign out.
          me.open ? null : make('div', { className: 'me' }, make('span', null, me.name), button(null, 'Sign out', leave, { className: 'plain' }))),
        this.count,
        this.list)
    )
    this.eye = new IntersectionObserver((seen) => {
      for (const { target, isIntersecting } of seen) {
        const card = [...this.cards.values()].find((card) => card.card === target)
        if (card) this.want(card, isIntersecting)
      }
    }, { rootMargin: '200px' })
    this.show(designs)
    this.timer = setInterval(() => void this.refresh(), EVERY)
    this.look = () => void this.refresh()
    document.addEventListener('visibilitychange', this.look)
  }

  async refresh() {
    if (document.hidden || this.closed) return
    try {
      const { designs } = await ask('/api/designs')
      if (!this.closed) this.show(designs)
    } catch (error) {
      // The list stays as it was last known: the next time may go better.
      if (!this.closed && error instanceof Refused && error.status === 401) signIn()
    }
  }

  /** Puts the designs in place; what is there already stays there. */
  show(/** @type {Design[]} */ designs) {
    /** @type {Map<string, Design[]>} */
    const folders = new Map()
    for (const design of [...designs].sort((a, b) => b.updated - a.updated)) folders.set(design.folder, [...(folders.get(design.folder) ?? []), design])
    this.count.textContent = designs.length ? many(designs.length, 'design') : ''
    for (const [id, card] of this.cards) {
      if (designs.some((design) => design.id === id)) continue
      this.eye.unobserve(card.card)
      if (card.url) URL.revokeObjectURL(card.url)
      this.cards.delete(id)
      this.line = this.line.filter((other) => other !== card)
    }
    const sections = [...folders].map(([folder, inside]) => {
      const known = /** @type {HTMLElement | undefined} */ ([...this.list.children].find((section) => section instanceof HTMLElement && section.dataset.folder === folder))
      const section = known ?? make('section', { 'data-folder': folder }, make('h2', null, folder || (folders.size > 1 ? 'No workspace' : 'Designs'), make('small')), make('ul'))
      const count = section.querySelector('h2 small')
      if (count) count.textContent = String(inside.length)
      const list = /** @type {HTMLElement} */ (section.lastElementChild)
      place(list, inside.map((design) => this.card(design)))
      return section
    })
    place(this.list, designs.length ? sections : [this.empty ??= empty(this.me)])
  }

  card(/** @type {Design} */ design) {
    let card = this.cards.get(design.id)
    if (!card) {
      const [frame, name, when, by] = [make('div', { className: 'picture' }), make('strong'), make('time'), make('span')]
      const link = make('a', { href: `/d/${design.id}` }, frame, make('div', { className: 'about' }, name, when, by))
      card = { card: make('li', null, link), frame, name, when, by, design, drawn: 0 }
      this.cards.set(design.id, card)
      this.eye.observe(card.card)
    } else if (card.design.version !== design.version && card.wanted) {
      card.design = design
      this.want(card, true)
    }
    card.design = design
    card.name.textContent = design.name
    card.when.textContent = ago(design.updated)
    card.when.dateTime = new Date(design.updated).toISOString()
    // Who made it, and who was at it last if it was another.
    const { by, author } = design
    card.by.textContent = author && author !== by ? `${author}, edited by ${by}` : by
    return card.card
  }

  want(/** @type {Card} */ card, /** @type {boolean} */ seen) {
    card.wanted = seen
    this.line = this.line.filter((other) => other !== card)
    if (!seen || card.drawn === card.design.version) return
    this.line.push(card)
    void this.work()
  }

  /** Makes the pictures one after another, with one canvas for all. */
  async work() {
    if (this.busy) return
    this.busy = true
    for (let card; !this.closed && (card = this.line.shift()); ) {
      const { id, version } = card.design
      try {
        const kept = await this.picture(id, version)
        if (this.closed) break
        card.drawn = version
        if (card.url) URL.revokeObjectURL(card.url)
        card.url = kept.blob ? URL.createObjectURL(kept.blob) : undefined
        card.frame.replaceChildren(...(card.url ? [make('img', { src: card.url, alt: '', width: WIDE, height: HIGH, decoding: 'async' })] : [make('span', null, 'Nothing on it yet')]))
      } catch (error) {
        if (this.closed) break
        // It has its name, and is drawn again with its next version.
        if (!card.url) card.frame.replaceChildren(make('span', null, 'No picture'))
        console.warn(`The picture of a design was not made: ${words(error)}`)
      }
    }
    this.busy = false
  }

  /** @returns {Promise<Kept>} */
  async picture(/** @type {string} */ id, /** @type {number} */ version) {
    const known = await stored(id)
    if (known?.version === version) return known
    const { manifest } = await ask(`/api/designs/${id}`)
    const page = manifest.pages.find((/** @type {any} */ page) => page.layers) ?? null
    const pack = page?.pack ?? ''
    const blob = known && known.pack === pack ? known.blob : page && (await this.draw(id, manifest, pack))
    const kept = { version, pack, blob }
    void keep(id, kept)
    return kept
  }

  async draw(/** @type {string} */ id, /** @type {any} */ manifest, /** @type {string} */ pack) {
    const [{ Stage, Scene }, { Page, start }, { Media }, { load, sources, ground, whole }] = await Promise.all([import('./stage.js'), import('./core.js'), import('./media.js'), import('./view.js')])
    await start()
    if (!this.stage || this.stage.gl.isContextLost()) {
      const again = !!this.stage
      this.stage = new Stage(make('canvas', { width: WIDE, height: HIGH }), () => {})
      // Once a program stopped the GPU, no picture here is worth another try.
      this.stage.wary = again
    }
    const { stage } = this
    const page = new Page(await load(id, pack))
    const media = new Media(stage, () => {})
    /** @type {import('./stage.js').Scene | undefined} */
    let scene
    try {
      scene = new Scene(stage, page)
      const rect = whole(page.head)
      if (!rect) return null
      const margin = 24
      const zoom = Math.min((WIDE - margin * 2) / Math.max(rect[2] - rect[0], 1), (HIGH - margin * 2) / Math.max(rect[3] - rect[1], 1), 2)
      const camera = { zoom, x: WIDE / 2 - ((rect[0] + rect[2]) / 2) * zoom, y: HIGH / 2 - ((rect[1] + rect[3]) / 2) * zoom }
      media.sources = sources(id, manifest)
      media.emoji(page.emoji)
      page.live(undefined)
      page.step(null, false, rect, false, true)
      const { poses, time } = page.parts()
      scene.pose(poses, time)
      media.want(scene, rect, zoom, true)
      const draw = () => stage.draw(scene ?? null, { camera, clear: ground(page.head).color, pictures: media.get })
      draw()
      // Pictures and programs have a while to come: without them it is drawn all the same.
      for (const end = performance.now() + 5000; (media.waits || scene.waits) && performance.now() < end; ) await new Promise((done) => setTimeout(done, 16))
      draw()
      return await new Promise((done) => stage.canvas.toBlob(done, 'image/webp', 0.9))
    } finally {
      media.close()
      scene?.close()
      page.close()
    }
  }

  close() {
    this.closed = true
    clearInterval(this.timer)
    document.removeEventListener('visibilitychange', this.look)
    this.eye.disconnect()
    for (const { url } of this.cards.values()) if (url) URL.revokeObjectURL(url)
    this.stage?.gl.getExtension('WEBGL_lose_context')?.loseContext()
  }
}

/** Puts children in their order, and moves none that is in its place. */
function place(/** @type {HTMLElement} */ list, /** @type {HTMLElement[]} */ children) {
  children.forEach((child, at) => {
    if (list.children[at] !== child) list.insertBefore(child, list.children[at] ?? null)
  })
  while (list.children.length > children.length) list.lastElementChild?.remove()
}

/** What brings the first design here. */
function empty(/** @type {import('./app.js').Me} */ me) {
  const command = (/** @type {string} */ text) =>
    make('div', { className: 'line' }, make('b', { 'aria-hidden': 'true' }, '$'), make('code', null, text), button(null, 'Copy', async () => say((await copy(text)) ? 'Copied' : 'It could not be copied: select it by hand')))
  return make('section', { className: 'empty' },
    make('img', { className: 'pencil', src: '/assets/pencil.svg', alt: '' }),
    make('h1', null, 'No designs yet'),
    make('p', null, 'In the folder of a design, two commands bring it here.'),
    make('ol', null, make('li', null, command(me.open ? 'fastpencil setup' : `fastpencil login ${location.origin}`)), make('li', null, command('fastpencil push'))))
}

// PICTURES THAT ARE KEPT

const STORE = 'fastpencil'

/** @returns {Promise<IDBDatabase>} */
function database() {
  return new Promise((done, fail) => {
    const asked = indexedDB.open(STORE, 1)
    asked.onupgradeneeded = () => asked.result.createObjectStore('pictures')
    asked.onsuccess = () => done(asked.result)
    asked.onerror = () => fail(asked.error)
  })
}

/** @returns {Promise<any>} */
async function within(/** @type {IDBTransactionMode} */ mode, /** @type {(store: IDBObjectStore) => IDBRequest} */ run) {
  const base = await database()
  try {
    return await new Promise((done, fail) => {
      const asked = run(base.transaction('pictures', mode).objectStore('pictures'))
      asked.onsuccess = () => done(asked.result)
      asked.onerror = () => fail(asked.error)
    })
  } finally {
    base.close()
  }
}

/** A window that keeps nothing draws them again. @returns {Promise<Kept | undefined>} */
const stored = (/** @type {string} */ id) => within('readonly', (store) => store.get(id)).catch(() => undefined)
const keep = (/** @type {string} */ id, /** @type {Kept} */ kept) => within('readwrite', (store) => store.put(kept, id)).catch(() => {})
