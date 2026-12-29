// @ts-check
// One design, as it is drawn: a canvas over the whole window, and little on it.

import { failed, signIn } from './app.js'
import { Damaged, Page, start } from './core.js'
import { ask, button, calm, colorOf, copy, icon, make, many, Refused, say, words } from './kit.js'
import { Live } from './live.js'
import { Marks } from './marks.js'
import { Media } from './media.js'
import { Search, Share } from './panels.js'
import { Scene, Stage } from './stage.js'

/**
 * @typedef {{ id: string, name: string, pack: string, layers: number }} PageOf
 * @typedef {{ pages: PageOf[], media: { name: string, hash: string, type: string }[] }} Manifest
 * @typedef {{ x: number, y: number, zoom: number }} Camera in points of the window
 * @typedef {import('./core.js').Head} Head
 */

const [LEAST, MOST] = [0.01, 256]
/** What the bars at the top and the bottom take. */
const [TOP, BOTTOM] = [44, 64]
const GLIDE = 220

const clamp = (/** @type {number} */ value, /** @type {number} */ low, /** @type {number} */ high) => Math.min(Math.max(value, low), high)

/** The bytes of a page: they never change, so the browser keeps them. */
export async function load(/** @type {string} */ design, /** @type {string} */ hash, /** @type {RequestInit} */ how = {}) {
  let answer
  try {
    answer = await fetch(`/api/designs/${design}/blobs/${hash}`, how)
    if (answer.ok) return await answer.arrayBuffer()
  } catch (error) {
    // One cut short on its way, or whose gzip is broken, ends here as well.
    throw answer?.ok ? new Damaged('The page arrived damaged') : new Refused(0, 'The server does not answer: check the connection and try again')
  }
  throw new Refused(answer.status, (await answer.json().catch(() => null))?.error ?? `The server answered ${answer.status}`)
}

/** Where the pictures of a version come from, by the name the packs have for them. */
export const sources = (/** @type {string} */ design, /** @type {Manifest} */ manifest) =>
  new Map(manifest.media.map(({ name, hash, type }) => [name.slice(name.indexOf('/') + 1), { url: `/api/designs/${design}/blobs/${hash}`, type }]))

/** The color behind a page: its own, unless it is one of the usual grays. */
export function ground(/** @type {Head} */ { background: [r, g, b] }) {
  const gray = Math.abs(r - g) < 0.02 && Math.abs(g - b) < 0.02
  const color = gray ? [6 / 255, 7 / 255, 7 / 255, 1] : [r, g, b, 1]
  return { color, pale: color[0] * 0.3 + color[1] * 0.59 + color[2] * 0.11 > 0.5 }
}

/** What all of these cover together. */
export const joined = (/** @type {number[][]} */ boxes) => (boxes.length ? [Math.min(...boxes.map((box) => box[0])), Math.min(...boxes.map((box) => box[1])), Math.max(...boxes.map((box) => box[2])), Math.max(...boxes.map((box) => box[3]))] : null)

export const boxOf = (/** @type {Head} */ { layers }, /** @type {number} */ at) => layers.box.slice(at * 4, at * 4 + 4)

/** What all the boards of a page cover; null if there are none. */
export function whole(/** @type {Head} */ head) {
  let box = null
  for (let at = 0; at < head.layers.id.length; at = head.layers.end[at]) if (!head.layers.hidden[at]) box = joined([...(box ? [box] : []), boxOf(head, at)])
  return box
}

export class View {
  /** @type {Stage} */ stage
  /** @type {Media} */ media
  /** @type {Page | undefined} */ page
  /** @type {Scene | undefined} */ scene
  /** @type {Live | undefined} */ live
  /** @type {Share | undefined} */ share
  /** @type {{ color: number[], pale: boolean } | undefined} */ ground
  /** Where the pointer is on the page. @type {{ x: number, y: number } | null} */ pointer = null
  /** @type {number | null} */ hovered = null
  /** @type {{ from: Camera, to: Camera, since: number } | undefined} */ gliding
  /** What spreads through the canvas from where an agent worked. @type {{ at: number[], color: number[], from: number } | undefined} */ ring
  /** What was last told of who changed what. @type {import('./live.js').News | undefined} */ news
  /** Where that was. @type {{ page: string, layers: string[] } | undefined} */ work
  /** The frame that is asked for. @type {number | undefined} */ request
  /** Where the camera was on each page. @type {Map<string, Camera>} */ cameras = new Map()
  // What `build` makes.
  /** @type {HTMLElement} */ place
  /** @type {HTMLElement} */ top
  /** @type {HTMLElement} */ title
  /** @type {HTMLElement} */ state
  /** @type {HTMLButtonElement} */ said
  /** @type {HTMLElement} */ faces
  /** @type {HTMLElement} */ strip
  /** @type {HTMLButtonElement} */ pager
  /** @type {HTMLButtonElement} */ size
  /** @type {HTMLElement} */ pages
  /** @type {HTMLElement} */ told
  /** @type {Marks} */ marks
  /** @type {Search} */ search
  /** The size of the window as last seen, in points. */ wide = 0
  high = 0
  closed = false
  pressed = false
  space = false
  syncing = false
  /** Whether a page is asked for past what the browser keeps. */ fresh = false

  /** @param {HTMLElement} place @param {import('./app.js').Me} me @param {any} design */
  constructor(place, me, design) {
    this.me = me
    this.id = design.id
    this.name = design.name
    /** @type {Manifest} */
    this.manifest = design.manifest
    /** The version shown, and the latest there is. */
    this.version = design.version
    this.latest = design.version
    /** @type {Camera} */
    this.camera = { x: 0, y: 0, zoom: 1 }
    /** The page shown, by its id. */
    this.shown = ''
    /** What it was made of. */
    this.pack = ''
    /** What was asked for last; an answer to anything before it is late. */
    this.turn = 0
    /** @type {number | null} */
    this.selected = null
    this.held = /** @type {Map<number, { x: number, y: number }>} */ (new Map())
    this.losses = Number(sessionStorage.getItem(this.key) ?? 0)

    this.canvas = make('canvas', { className: 'canvas', tabIndex: 0, role: 'application', 'aria-label': `${this.name}: arrows move the canvas, + and - zoom, ⌘K finds a layer` })
    this.build(place)
    try {
      this.stage = new Stage(this.canvas, () => this.wake())
    } catch (error) {
      this.notice(words(error))
      return
    }
    this.caution()
    this.media = new Media(this.stage, () => this.wake())
    this.listen()
    void this.open()
  }

  get key() {
    return `losses ${this.id}`
  }

  // WHAT IS AROUND THE CANVAS

  build(/** @type {HTMLElement} */ place) {
    const guest = this.me.role === 'share'
    const edits = this.me.role === 'edit' || this.me.role === 'admin'
    this.marks = new Marks(this)
    this.search = new Search(this)
    this.state = make('span', { className: 'state' }, make('i'), make('span', null, 'Connecting'))
    this.said = make('button', { type: 'button', className: 'news', hidden: true, onclick: () => this.follow() })
    this.faces = make('ul', { className: 'faces', 'aria-label': 'Watching now' })
    this.title = make('h1', null, this.name)
    this.top = make('header', { className: 'top' },
      !guest && make('a', { className: 'home-link', href: '/', title: 'All designs', 'aria-label': 'All designs' }, icon('home')),
      this.title, this.state, this.said, make('span', { className: 'gap' }), this.faces)
    if (edits) {
      this.share = new Share(this.id)
      this.top.append(this.share.button)
    }
    this.pages = make('div', { id: 'pages', className: 'menu', popover: 'auto', role: 'group', 'aria-label': 'Pages' })
    this.pager = button('pages', 'Pages', () => {}, { className: 'pager', 'aria-haspopup': 'true' })
    this.pager.setAttribute('popovertarget', 'pages')
    this.size = button(null, '100%', () => this.zoomTo(1), { className: 'size', title: 'Real size (0)' })
    this.strip = make('nav', { className: 'strip', 'aria-label': 'Canvas' },
      this.pager,
      button('search', 'Search', () => this.search.open(), { title: 'Find a layer (⌘K)' }),
      button('minus', 'Zoom out', () => this.zoomBy(1 / 1.5), { bare: true, title: 'Zoom out (-)' }),
      this.size,
      button('plus', 'Zoom in', () => this.zoomBy(1.5), { bare: true, title: 'Zoom in (+)' }))
    this.told = make('div', { className: 'told', role: 'alert', hidden: true })
    this.place = make('main', { className: 'view' }, this.canvas, this.marks.element, this.top, this.told, this.strip, this.pages, this.search.element, this.share?.element)
    place.append(this.place)
    this.pages.addEventListener('toggle', (event) => {
      if (/** @type {ToggleEvent} */ (event).newState === 'open') /** @type {HTMLElement | null} */ (this.pages.querySelector('[aria-current]') ?? this.pages.querySelector('button'))?.focus()
    })
    this.pages.addEventListener('keydown', (event) => {
      const [all, by] = [[...this.pages.querySelectorAll('button')], event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0]
      if (!by) return
      event.preventDefault()
      all[(all.indexOf(/** @type {any} */ (document.activeElement)) + by + all.length) % all.length]?.focus()
    })
  }

  /** Says what went wrong over the canvas, and what can be done. */
  notice(/** @type {string} */ text, /** @type {string} */ way = '', /** @type {() => void} */ run = () => {}) {
    this.told.hidden = !text
    this.told.replaceChildren(make('span', null, text), ...(way ? [button(null, way, () => (this.notice(''), run()))] : []))
  }

  list() {
    const rows = this.manifest.pages.map((page) =>
      make('button', { type: 'button', 'aria-current': page.id === this.shown ? 'page' : undefined, onclick: () => (this.pages.hidePopover(), this.canvas.focus(), void this.show(page.id)) },
        make('span', null, page.name || 'Untitled'), make('small', null, many(page.layers, 'layer'))))
    this.pages.replaceChildren(...rows)
    const name = this.manifest.pages.find((page) => page.id === this.shown)?.name || 'Pages'
    this.pager.lastChild?.replaceWith(make('span', null, name))
    this.pager.setAttribute('aria-label', `Pages: ${name} is shown`)
    document.title = `${this.name} · FastPencil`
    this.title.textContent = this.name
  }

  // PAGES AND VERSIONS

  async open() {
    const asked = new URLSearchParams(location.search)
    const page = this.manifest.pages.find((page) => page.id === asked.get('page')) ?? this.manifest.pages.find((page) => page.layers) ?? this.manifest.pages[0]
    if (!page) this.notice('This design has no pages')
    else await this.show(page.id, asked.get('layer'))
    if (this.closed) return
    this.live = new Live(this.id, {
      news: (news) => this.hear(news),
      people: (others) => this.meet(others),
      state: (state) => {
        this.state.dataset.state = state
        this.state.lastElementChild?.replaceWith(make('span', null, { live: 'Live', away: 'Reconnecting', full: 'Full: too many watch' }[state]))
      },
      ended: (error) => this.end(error),
    })
    this.point(null)
  }

  /** Goes to a page, and to a layer of it. */
  async show(/** @type {string} */ id, /** @type {string | null} */ layer = null) {
    const page = this.manifest.pages.find((page) => page.id === id)
    if (!page) return
    const own = ++this.turn
    const first = !this.page
    try {
      if (id !== this.shown || !this.page) {
        const next = await this.bring(page.pack)
        if (own !== this.turn || this.closed) return next.close()
        this.swap(next, page, false)
        const known = this.cameras.get(id)
        if (known) this.camera = { ...known }
        else this.fit(whole(next.head), true, 1)
      }
      this.notice(page.layers ? '' : 'Nothing on this page yet')
      const at = layer === null ? -1 : this.page?.head.layers.id.indexOf(layer) ?? -1
      if (at >= 0 && this.page) {
        this.select(at)
        this.fit(boxOf(this.page.head, at), first, first ? 1 : 2)
      } else if (layer !== null) say('This layer is not on the page any more')
      this.idle()
      // A version may have come while the page was on its way.
      void this.sync()
    } catch (error) {
      if (own === this.turn && !this.closed) this.stumble(error, () => this.show(id, layer))
    }
  }

  /** This design is not for whoever looks at it any more. */
  end(/** @type {Refused} */ error) {
    if (this.me.role === 'share') failed(new Refused(404, 'This link was ended, or the design was deleted: ask for another link'))
    else if (error.status === 401) signIn()
    else failed(error)
  }

  stumble(/** @type {unknown} */ error, /** @type {() => void} */ again) {
    if (error instanceof Refused && error.status === 401) return this.end(error)
    this.fresh = error instanceof Damaged
    this.notice(words(error), 'Try again', again)
  }

  /** A page taken apart, not shown yet. */
  async bring(/** @type {string} */ pack) {
    const [bytes] = await Promise.all([load(this.id, pack, this.fresh ? { cache: 'reload' } : {}), start()])
    this.fresh = false
    return new Page(bytes)
  }

  /** Puts a page on the canvas; one that follows another goes on where that was. */
  swap(/** @type {Page} */ next, /** @type {PageOf} */ { id, pack }, /** @type {boolean} */ follows) {
    let scene
    try {
      scene = new Scene(this.stage, next)
    } catch (error) {
      next.close()
      throw error
    }
    const [before, old] = [this.page, this.scene]
    const layer = follows && before && this.selected !== null ? before.head.layers.id[this.selected] : null
    if (before && !follows) this.cameras.set(this.shown, { ...this.camera })
    next.live(follows ? before : undefined)
    this.media.keep(sources(this.id, this.manifest), new Set(next.head.images))
    this.media.emoji(next.emoji)
    next.lighten()
    old?.close()
    before?.close()
    Object.assign(this, { page: next, scene, shown: id, pack, ground: ground(next.head), hovered: null })
    this.posed = false
    this.selected = layer === null ? null : Math.max(next.head.layers.id.indexOf(layer), -1)
    if (this.selected === -1) this.selected = null
    this.marks.take(next.head)
    this.list()
    this.address()
    this.point(null)
    this.wake()
  }

  /** The versions a push makes come here, and so does the latest after the line was cut. */
  hear(/** @type {import('./live.js').News} */ news) {
    if (news.version > this.latest) this.latest = news.version
    if (news.layers.length || news.who) this.news = news
    void this.sync()
  }

  /** Goes to the latest version, one step at a time: what arrives meanwhile is the next step. */
  async sync() {
    if (this.syncing) return
    this.syncing = true
    let wait = 500
    while ((this.version < this.latest || this.isOld) && !this.closed) {
      try {
        const design = await ask(`/api/designs/${this.id}`)
        if (this.closed) break
        if (design.version < this.latest) throw new Error('an older version came')
        await this.adopt(design)
        wait = 500
      } catch (error) {
        if (this.closed) break
        if (error instanceof Refused && (error.status === 401 || error.status === 404)) {
          this.end(error)
          break
        }
        if (error instanceof Damaged) this.fresh = true
        await new Promise((done) => setTimeout(done, wait))
        wait = Math.min(wait * 2, 15000)
      }
    }
    this.syncing = false
  }

  /** Whether the page shown is of a version before the one that is known. */
  get isOld() {
    const page = this.manifest.pages.find((page) => page.id === this.shown)
    return !!this.page && page?.pack !== this.pack
  }

  async adopt(/** @type {any} */ design) {
    /** @type {Manifest} */
    const manifest = design.manifest
    const page = manifest.pages.find((page) => page.id === this.shown) ?? manifest.pages.find((page) => page.layers) ?? manifest.pages[0]
    const changed = manifest.pages.filter((page) => page.layers && this.manifest.pages.every((other) => other.pack !== page.pack))
    const own = this.turn
    const next = page && page.pack !== this.pack ? await this.bring(page.pack) : null
    if (this.closed) return next?.close()
    this.manifest = manifest
    this.version = design.version
    this.name = design.name
    if (own !== this.turn || !page) {
      // Whoever went to another page meanwhile gets that one, by its own way.
      next?.close()
      this.list()
    } else if (next) {
      const same = page.id === this.shown
      const bare = same && !this.page?.head.layers.id.length
      this.swap(next, page, same)
      if (!same || bare) this.fit(whole(next.head), !bare, 1)
      this.notice(page.layers ? '' : 'Nothing on this page yet')
    } else {
      this.media.keep(sources(this.id, manifest), new Set(this.page?.head.images))
      this.list()
      this.wake()
    }
    this.credit(changed)
    this.idle()
  }

  /** Says who changed what, and marks it for a moment. */
  credit(/** @type {PageOf[]} */ changed) {
    const { news } = this
    this.news = undefined
    if (!news || !this.page) return
    // The person, and the agent that did it for them.
    const name = news.who && news.by && news.who !== news.by ? `${news.by} with ${news.who}` : news.by || news.who
    const color = news.who ? colorOf(news.who) : '#e9ece4'
    const here = news.layers.map((id) => this.page?.head.layers.id.indexOf(id) ?? -1).filter((at) => at >= 0)
    const elsewhere = here.length ? undefined : changed.find((page) => page.id !== this.shown)
    const text = `${name} changed ${news.layers.length ? many(news.layers.length, 'layer') : 'the design'}${elsewhere ? ` on ${elsewhere.name}` : ''}`
    this.said.hidden = false
    this.said.style.setProperty('--agent', color)
    this.said.replaceChildren(icon('cursor'), make('span', null, text))
    say(text, false)
    this.work = { page: elsewhere?.id ?? this.shown, layers: news.layers }
    if (here.length) {
      const boxes = here.map((at) => boxOf(/** @type {Page} */ (this.page).head, at))
      this.marks.changed(boxes, color, name)
      const box = /** @type {number[]} */ (joined(boxes))
      const [r, g, b] = [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16) / 255)
      if (!calm()) this.ring = { at: [(box[0] + box[2]) / 2, (box[1] + box[3]) / 2], color: [r, g, b], from: performance.now() }
      this.wake()
    }
  }

  /** Goes to where the last work was. */
  async follow() {
    if (!this.work) return
    await this.show(this.work.page)
    const { page } = this
    const boxes = page ? this.work.layers.map((id) => page.head.layers.id.indexOf(id)).filter((at) => at >= 0).map((at) => boxOf(page.head, at)) : []
    this.fit(joined(boxes) ?? (page ? whole(page.head) : null), false, 1)
  }

  /** While nothing else is asked for, the pages beside this one are brought to the browser's own store. */
  idle() {
    const { pages } = this.manifest
    const at = pages.findIndex((page) => page.id === this.shown)
    clearTimeout(this.rest)
    this.rest = window.setTimeout(() => {
      for (const page of [pages[at + 1], pages[at - 1]]) if (page?.layers) fetch(`/api/designs/${this.id}/blobs/${page.pack}`, { priority: 'low' }).then((answer) => answer.arrayBuffer()).catch(() => {})
    }, 800)
  }

  // THE CAMERA

  /** The part of the window the design is seen in: what is around it leaves that free. */
  get room() {
    const { clientWidth: width, clientHeight: height } = this.place
    return { width, height, middle: [width / 2, (TOP + height - BOTTOM) / 2], inner: [width, height - TOP - BOTTOM] }
  }

  /** Shows a box of the page whole. */
  fit(/** @type {number[] | null} */ box, at_once = false, most = MOST) {
    if (!box) return
    const { middle, inner } = this.room
    const margin = Math.min(64, inner[0] * 0.06, inner[1] * 0.08)
    const zoom = clamp(Math.min((inner[0] - margin * 2) / Math.max(box[2] - box[0], 1), (inner[1] - margin * 2) / Math.max(box[3] - box[1], 1)), LEAST, most)
    this.glide({ zoom, x: middle[0] - ((box[0] + box[2]) / 2) * zoom, y: middle[1] - ((box[1] + box[3]) / 2) * zoom }, at_once)
  }

  glide(/** @type {Camera} */ to, at_once = false) {
    if (at_once || calm()) {
      this.camera = to
      this.gliding = undefined
    } else this.gliding = { from: { ...this.camera }, to, since: performance.now() }
    this.wake()
  }

  /** Zooms about a point of the window, which stays where it is. */
  zoomAt(/** @type {number} */ x, /** @type {number} */ y, /** @type {number} */ by, smooth = false) {
    const from = smooth && this.gliding ? this.gliding.to : this.camera
    const zoom = clamp(from.zoom * by, LEAST, MOST)
    const to = { zoom, x: x - ((x - from.x) * zoom) / from.zoom, y: y - ((y - from.y) * zoom) / from.zoom }
    this.glide(to, !smooth)
  }

  zoomBy(/** @type {number} */ by) {
    const [x, y] = this.room.middle
    this.zoomAt(x, y, by, true)
  }

  zoomTo(/** @type {number} */ zoom) {
    this.zoomBy(zoom / (this.gliding?.to ?? this.camera).zoom)
  }

  pan(/** @type {number} */ x, /** @type {number} */ y) {
    this.gliding = undefined
    this.camera = { ...this.camera, x: this.camera.x + x, y: this.camera.y + y }
    this.wake()
  }

  /** The way of a camera that glides: the zoom in even steps to the eye, and the place along with it. */
  steer(/** @type {number} */ now) {
    if (!this.gliding) return
    const { from, to, since } = this.gliding
    const part = 1 - (1 - clamp((now - since) / GLIDE, 0, 1)) ** 4
    const zoom = from.zoom * (to.zoom / from.zoom) ** part
    const share = Math.abs(to.zoom - from.zoom) > 1e-6 ? (zoom - from.zoom) / (to.zoom - from.zoom) : part
    this.camera = { zoom, x: from.x + (to.x - from.x) * share, y: from.y + (to.y - from.y) * share }
    if (part >= 1) {
      this.camera = to
      this.gliding = undefined
    }
  }

  onPage(/** @type {number} */ x, /** @type {number} */ y) {
    return { x: (x - this.camera.x) / this.camera.zoom, y: (y - this.camera.y) / this.camera.zoom }
  }

  // A FRAME

  /** Something changed: it is drawn with the next frame of the screen. */
  wake() {
    this.stale = true
    this.request ??= requestAnimationFrame((now) => this.frame(now))
  }

  /** The marks alone changed: the page stays as it is. */
  stir() {
    this.request ??= requestAnimationFrame((now) => this.frame(now))
  }

  frame(/** @type {number} */ time) {
    this.request = undefined
    if (this.closed) return
    const now = Math.max(time, performance.now())
    this.steer(now)
    if (this.stale) {
      this.stale = false
      this.draw(now)
    }
    if (this.gliding) this.wake()
    if (this.marks.draw(now)) this.stir()
    const percent = `${this.camera.zoom < 0.1 ? (this.camera.zoom * 100).toFixed(1) : Math.round(this.camera.zoom * 100)}%`
    if (this.size.textContent !== percent) this.size.textContent = percent
  }

  draw(/** @type {number} */ now) {
    const { page, scene, stage, camera } = this
    if (stage.gl.isContextLost()) return
    const { width, height } = this.canvas
    const dense = width / Math.max(this.place.clientWidth, 1)
    const [low, high] = [this.onPage(0, 0), this.onPage(this.place.clientWidth, this.place.clientHeight)]
    const seen = [low.x, low.y, high.x, high.y]
    if (page && scene) {
      const quiet = calm()
      if (page.moves || !this.posed || scene.runs(seen)) {
        const more = page.step(this.pointer, !!this.pressed, seen, !quiet && scene.runs(seen), quiet)
        const { poses, time } = page.parts()
        scene.pose(poses, time)
        this.posed = true
        if (more) this.wake()
      }
      this.media.want(scene, seen, camera.zoom * dense, quiet)
    }
    const since = this.ring ? (now - this.ring.from) / 1000 : 0
    if (since > 1.6) this.ring = undefined
    if (this.ring) this.wake()
    const { color, pale } = this.ground ?? { color: [6 / 255, 7 / 255, 7 / 255, 1], pale: false }
    // On whole pixels, so that the points do not swim.
    const origin = [camera.x, camera.y].map((at) => Math.round(((at % 24) + 24) % 24 * dense) / dense)
    const hand = this.ring ? [this.ring.at[0] * camera.zoom + camera.x, this.ring.at[1] * camera.zoom + camera.y] : [0, 0]
    stage.draw(scene ?? null, {
      camera: { x: camera.x * dense, y: camera.y * dense, zoom: camera.zoom * dense },
      clear: color,
      pictures: this.media.get,
      lattice: { size: [width / dense, height / dense], origin: [origin[0], origin[1]], hand: [hand[0], hand[1]], agent: [...(this.ring?.color ?? [0, 0, 0]), this.ring ? 1 : 0], dense, time: since, pale },
    })
  }

  // WHAT THE PERSON DOES

  /** The layer at a point: as in the app, the whole of a component, or else the board. */
  pick(/** @type {{ x: number, y: number }} */ { x, y }, /** @type {'whole' | 'deeper' | 'deepest'} */ how) {
    if (!this.page) return null
    const { kind, parent, end, hidden, box } = this.page.head.layers
    /** @type {number[]} */
    let chain = []
    for (let at = 0; at < end.length; ) {
      const within = x >= box[at * 4] && y >= box[at * 4 + 1] && x <= box[at * 4 + 2] && y <= box[at * 4 + 3]
      if (hidden[at] || (parent[at] < 0 && !within)) {
        at = end[at]
        continue
      }
      if (within) {
        chain = chain.filter((above) => end[above] > at)
        chain.push(at)
      }
      at++
    }
    if (!chain.length) return null
    if (how === 'deepest') return chain[chain.length - 1]
    const current = chain.indexOf(this.selected ?? -1)
    if (how === 'deeper' && current >= 0) return chain[Math.min(current + 1, chain.length - 1)]
    return chain.find((at) => kind[at] === 'component' || kind[at] === 'instance') ?? chain[0]
  }

  select(/** @type {number | null} */ at) {
    this.selected = at
    this.marks.select()
    this.address()
    this.stir()
  }

  /** The address always leads to what is seen. */
  address() {
    const layer = this.selected === null ? null : this.page?.head.layers.id[this.selected]
    const query = [`page=${this.shown}`, ...(layer ? [`layer=${layer}`] : [])].join('&')
    if (location.search !== `?${query}`) history.replaceState(null, '', `/d/${this.id}?${query}`)
  }

  async copyId() {
    if (this.selected === null || !this.page) return
    const id = this.page.head.layers.id[this.selected]
    say((await copy(id)) ? `Copied ${id}` : 'It could not be copied: select it by hand')
  }

  replay() {
    if (!this.page) return
    this.page.replay(this.selected ?? -1)
    this.wake()
  }

  /** The pointer of this person, on the page: what is under it may answer, and the others see it. */
  point(/** @type {{ x: number, y: number } | null} */ at) {
    this.pointer = at
    this.live?.point({ page: this.shown || null, x: at && Math.round(at.x * 10) / 10, y: at && Math.round(at.y * 10) / 10 })
    if (this.page?.moves || this.page?.head.programs.some((program) => program.pointer)) this.wake()
  }

  meet(/** @type {import('./live.js').Person[]} */ others) {
    this.marks.people(others)
    const faces = others.slice(0, 4).map((person) => {
      const page = this.manifest.pages.find((page) => page.id === person.page)
      const about = page ? `${person.name}, on ${page.name}` : person.name
      return make('li', null, make('button', { type: 'button', title: about, 'aria-label': `Go to ${about}`, onclick: () => void this.join(person.id) }, [...person.name][0]?.toUpperCase() ?? '?'))
    })
    if (others.length > 4) faces.push(make('li', { className: 'more', title: others.slice(4, 24).map((person) => person.name).join(', ') }, `+${others.length - 4}`))
    // While a hand is on one of them it stays the same element.
    const text = faces.map((face) => face.textContent + (face.firstElementChild?.getAttribute('title') ?? face.title)).join('\n')
    if (text !== this.faces.dataset.text) this.faces.replaceChildren(...faces)
    this.faces.dataset.text = text
    this.stir()
  }

  /** Goes to where somebody else is. */
  async join(/** @type {string} */ id) {
    const person = this.live?.others.find((person) => person.id === id)
    if (!person?.page) return
    await this.show(person.page)
    if (person.x === null || person.y === null) return
    const { middle } = this.room
    this.glide({ zoom: this.camera.zoom, x: middle[0] - person.x * this.camera.zoom, y: middle[1] - person.y * this.camera.zoom })
  }

  listen() {
    const { canvas, held } = this
    this.ends = new AbortController()
    const on = (/** @type {EventTarget} */ target, /** @type {string} */ name, /** @type {(event: any) => void} */ run, passive = true) => target.addEventListener(name, run, { signal: this.ends?.signal, passive })
    const wheel = (/** @type {WheelEvent} */ event) => {
      event.preventDefault()
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? this.place.clientHeight : 1
      const [x, y] = [event.deltaX * unit, event.deltaY * unit]
      this.gliding = undefined
      // A notch of a wheel is far more than a pinch says at a time.
      if (event.ctrlKey || event.metaKey) this.zoomAt(event.clientX, event.clientY, Math.exp(-clamp(y, -24, 24) * 0.01))
      else if (event.shiftKey && !x) this.pan(-y, 0)
      else this.pan(-x, -y)
    }
    on(canvas, 'wheel', wheel, false)
    on(this.marks.element, 'wheel', wheel, false)
    // Safari tells of a pinch in its own way.
    let pinch = 1
    on(document, 'gesturestart', (event) => (event.preventDefault(), (pinch = 1)), false)
    on(document, 'gesturechange', (event) => {
      event.preventDefault()
      if (held.size) return
      this.zoomAt(event.clientX, event.clientY, event.scale / pinch)
      pinch = event.scale
    }, false)

    /** @type {{ x: number, y: number, moved: boolean, button: number } | null} */
    let press = null
    on(canvas, 'pointerdown', (event) => {
      if (event.button > 1) return
      canvas.setPointerCapture(event.pointerId)
      held.set(event.pointerId, { x: event.clientX, y: event.clientY })
      press = held.size === 1 ? { x: event.clientX, y: event.clientY, moved: false, button: event.button } : null
      this.gliding = undefined
      this.pressed = held.size === 1 && !event.button && !this.space
      this.point(this.onPage(event.clientX, event.clientY))
    })
    on(canvas, 'pointermove', (event) => {
      const last = held.get(event.pointerId)
      if (!last) {
        const at = this.onPage(event.clientX, event.clientY)
        this.hover(event.pointerType === 'touch' ? null : this.pick(at, event.metaKey || event.ctrlKey ? 'deepest' : 'whole'))
        return this.point(at)
      }
      if (press && !press.moved && Math.hypot(event.clientX - press.x, event.clientY - press.y) < 4) return
      if (press && !press.moved) {
        press.moved = true
        this.pressed = false
        this.hover(null)
        canvas.classList.add('grabbing')
      }
      const others = [...held].filter(([id]) => id !== event.pointerId).map(([, at]) => at)
      held.set(event.pointerId, { x: event.clientX, y: event.clientY })
      if (others.length) {
        // Two fingers: the page stays under both.
        const [other] = others
        const far = Math.hypot(event.clientX - other.x, event.clientY - other.y) / Math.max(Math.hypot(last.x - other.x, last.y - other.y), 1)
        this.pan((event.clientX - last.x) / 2, (event.clientY - last.y) / 2)
        this.zoomAt((event.clientX + other.x) / 2, (event.clientY + other.y) / 2, far)
      } else this.pan(event.clientX - last.x, event.clientY - last.y)
    })
    const up = (/** @type {PointerEvent} */ event) => {
      held.delete(event.pointerId)
      this.pressed = false
      canvas.classList.remove('grabbing')
      if (press && !press.moved && event.type === 'pointerup' && press.button === 0 && !this.space) {
        const how = event.metaKey || event.ctrlKey ? 'deepest' : performance.now() - (this.clicked ?? 0) < 350 ? 'deeper' : 'whole'
        this.clicked = performance.now()
        this.select(this.pick(this.onPage(event.clientX, event.clientY), how))
      }
      press = null
      this.point(event.pointerType === 'touch' ? null : this.onPage(event.clientX, event.clientY))
    }
    on(canvas, 'pointerup', up)
    on(canvas, 'pointercancel', up)
    on(canvas, 'pointerleave', () => {
      if (held.size) return
      this.hover(null)
      this.point(null)
    })
    on(canvas, 'contextmenu', (event) => event.ctrlKey && event.preventDefault(), false)

    on(document, 'keydown', (event) => this.key_down(event), false)
    on(document, 'keyup', (event) => {
      if (event.key !== ' ') return
      this.space = false
      canvas.classList.remove('grab')
    })
    on(window, 'blur', () => {
      this.space = false
      canvas.classList.remove('grab')
    })
    on(document, 'visibilitychange', () => (document.hidden ? this.media.rest() : this.wake()))
    on(matchMedia('(prefers-reduced-motion: reduce)'), 'change', () => ((this.posed = false), this.wake()))

    on(canvas, 'webglcontextlost', (event) => this.lost(event), false)
    on(canvas, 'webglcontextrestored', () => this.restored())

    this.sight = new ResizeObserver(([{ contentRect, devicePixelContentBoxSize }]) => {
      const exact = devicePixelContentBoxSize?.[0]
      const width = exact?.inlineSize ?? Math.round(contentRect.width * devicePixelRatio)
      const height = exact?.blockSize ?? Math.round(contentRect.height * devicePixelRatio)
      if (!width || !height) return
      const [was, high] = [this.wide, this.high]
      Object.assign(this, { wide: contentRect.width, high: contentRect.height })
      this.canvas.width = width
      this.canvas.height = height
      // What was in the middle stays there.
      if (was && high && (was !== contentRect.width || high !== contentRect.height)) this.pan((contentRect.width - was) / 2, (contentRect.height - high) / 2)
      // Now, not with the next frame: a canvas of a new size is empty.
      this.stale = true
      cancelAnimationFrame(this.request ?? 0)
      this.frame(performance.now())
    })
    try {
      this.sight.observe(canvas, { box: 'device-pixel-content-box' })
    } catch {
      this.sight.observe(canvas)
    }
  }

  hover(/** @type {number | null} */ at) {
    if (this.hovered === at) return
    this.hovered = at
    this.stir()
  }

  key_down(/** @type {KeyboardEvent} */ event) {
    const command = event.metaKey || event.ctrlKey
    if (command && event.key.toLowerCase() === 'k') {
      event.preventDefault()
      return this.search.open()
    }
    const target = event.target instanceof Element ? event.target : null
    if (command || event.altKey || target?.closest('input, dialog, [popover]')) return
    const far = event.shiftKey ? 240 : 60
    const step = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [far, 0], ArrowRight: [-far, 0], ArrowUp: [0, far], ArrowDown: [0, -far] })[event.key]
    if (step) this.pan(...step)
    else if (event.key === ' ' && !target?.closest('button, a')) {
      this.space = true
      this.canvas.classList.add('grab')
    } else if (event.shiftKey && event.code === 'Digit1') this.fit(this.page ? whole(this.page.head) : null, false, 1)
    else if (event.shiftKey && event.code === 'Digit2' && this.page && this.selected !== null) this.fit(boxOf(this.page.head, this.selected))
    else if (event.key === '0') this.zoomTo(1)
    else if (event.key === '+' || event.key === '=') this.zoomBy(1.5)
    else if (event.key === '-' || event.key === '_') this.zoomBy(1 / 1.5)
    else if (event.key === 'p' || event.key === 'P') this.replay()
    else if (event.key === 'PageDown' || event.key === 'PageUp') {
      const { pages } = this.manifest
      const next = pages[pages.findIndex((page) => page.id === this.shown) + (event.key === 'PageDown' ? 1 : -1)]
      if (next) void this.show(next.id)
    } else if (event.key === 'Escape' && this.selected !== null) this.select(null)
    else return
    event.preventDefault()
  }

  // THE GPU, WHEN IT STOPS

  /** What stopped it last time is not run again: first programs that are not ours, then all. */
  caution() {
    this.stage.wary = this.losses > 0
    this.stage.waryOfAll = this.losses > 1
  }

  lost(/** @type {Event} */ event) {
    event.preventDefault()
    this.media.rest()
    this.losses++
    sessionStorage.setItem(this.key, String(this.losses))
    // A browser that blames the page may not give the GPU back.
    clearTimeout(this.waiting)
    this.waiting = window.setTimeout(() => this.notice('The graphics of this browser stopped', 'Start them again', () => location.reload()), 4000)
  }

  async restored() {
    clearTimeout(this.waiting)
    this.caution()
    this.stage.begin()
    this.media.again()
    const id = this.shown
    const page = this.manifest.pages.find((page) => page.id === id)
    if (!page) return
    const own = ++this.turn
    try {
      const next = await this.bring(page.pack)
      if (own !== this.turn || this.closed) return next.close()
      this.forget()
      this.swap(next, page, true)
      const left = this.scene?.programs.some((slot) => !slot.trusted)
      this.notice('')
      if (left) this.notice('The graphics stopped, so the shaders of this design are left out', 'Run them again', () => this.dare())
    } catch (error) {
      if (own === this.turn && !this.closed) this.stumble(error, () => this.restored())
    }
  }

  /** What was on the GPU went with it: there is nothing to let go of. */
  forget() {
    this.scene = undefined
  }

  /** The person says that the shaders may run after all. */
  dare() {
    this.losses = 0
    sessionStorage.removeItem(this.key)
    this.caution()
    this.wake()
  }

  close() {
    this.closed = true
    this.ends?.abort()
    this.sight?.disconnect()
    clearTimeout(this.rest)
    clearTimeout(this.waiting)
    this.live?.close()
    this.search.close()
    this.media?.close()
    this.scene?.close()
    this.page?.close()
    this.stage?.gl.getExtension('WEBGL_lose_context')?.loseContext()
  }
}
