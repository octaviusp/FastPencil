// @ts-check
// What opens over the canvas: finding a layer, and links for who has no key.

import { ago, ask, button, copy, icon, make, many, words } from './kit.js'

/** How many findings are shown: whoever sees more than these types another letter. */
const ROWS = 60
/** @type {Record<string, import('./kit.js').Icon>} */
const KINDS = { frame: 'frame', group: 'group', section: 'frame', component: 'component', variants: 'component', instance: 'instance', rect: 'rect', ellipse: 'ellipse', vector: 'vector', text: 'text', layer: 'rect' }

const plain = (/** @type {string} */ text) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()

/** How well a name answers to what was typed, 0 the best; -1 if it does not. */
function rank(/** @type {string} */ name, /** @type {string[]} */ asked) {
  let worst = 0
  for (const word of asked) {
    const at = name.indexOf(word)
    if (at < 0) return -1
    worst = Math.max(worst, name === word ? 0 : at === 0 ? 1 : /[\s/_-]/.test(name[at - 1]) ? 2 : 3)
  }
  return worst
}

export class Search {
  /** The page whose names are at hand. @type {import('./core.js').Page | undefined} */ known
  /** Those names as they are searched. @type {string[] | undefined} */ names

  /** @param {import('./view.js').View} view */
  constructor(view) {
    this.view = view
    this.input = make('input', { type: 'text', placeholder: 'Find a layer or a page', autocomplete: 'off', spellcheck: false, role: 'combobox', 'aria-label': 'Find a layer or a page', 'aria-expanded': 'true', 'aria-controls': 'found', 'aria-autocomplete': 'list', oninput: () => this.find() })
    this.list = make('ul', { id: 'found', role: 'listbox', 'aria-label': 'Layers' })
    this.note = make('p', { role: 'status' })
    this.element = make('dialog', { className: 'search', 'aria-label': 'Find a layer', onclick: (/** @type {Event} */ event) => event.target === this.element && this.element.close(), onclose: () => view.canvas.focus() },
      make('div', null, make('label', null, icon('search'), this.input), this.list, this.note))
    this.input.addEventListener('keydown', (event) => {
      const by = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0
      if (by) this.go((this.at + by + this.found.length) % Math.max(this.found.length, 1))
      else if (event.key === 'Enter') this.take(this.at)
      else return
      event.preventDefault()
    })
    /** @type {{ name: string, about: string, icon: import('./kit.js').Icon, run: () => void }[]} */
    this.found = []
    this.at = 0
  }

  open() {
    if (this.element.open) return this.input.select()
    // The names as they are searched, made when they first are.
    if (this.known !== this.view.page) this.names = this.view.page?.head.layers.name.map(plain)
    this.known = this.view.page
    this.element.showModal()
    this.input.value = ''
    this.find()
  }

  close() {
    if (this.element.open) this.element.close()
  }

  find() {
    const { view, names = [] } = this
    const asked = plain(this.input.value).split(/\s+/).filter(Boolean)
    const layers = view.page?.head.layers
    /** @type {{ at: number, rank: number }[][]} */
    const ranks = [[], [], [], []]
    let count = 0
    // With nothing typed: the boards.
    for (let at = 0; layers && at < names.length; at++) {
      if (!asked.length && layers.parent[at] >= 0) continue
      const good = asked.length === 1 && layers.id[at] === asked[0] ? 0 : rank(names[at], asked)
      if (good < 0) continue
      count++
      if (ranks[good].length < ROWS) ranks[good].push({ at, rank: good })
    }
    const pages = view.manifest.pages.filter((page) => page.id !== view.shown && rank(plain(page.name), asked) >= 0)
    const total = count + pages.length
    this.found = [
      ...ranks.flat().map(({ at }) => ({
        name: layers?.name[at] || layers?.kind[at] || '',
        about: this.above(at),
        icon: KINDS[layers?.kind[at] ?? ''] ?? 'rect',
        run: () => void view.show(view.shown, layers?.id[at] ?? null),
      })),
      ...pages.map((page) => ({ name: page.name, about: many(page.layers, 'layer'), icon: /** @type {const} */ ('pages'), run: () => void view.show(page.id) })),
    ].slice(0, ROWS)
    this.list.replaceChildren(...this.found.map((one, at) =>
      make('li', { id: `found-${at}`, role: 'option', onclick: () => this.take(at), onpointermove: () => this.at !== at && this.go(at, false) }, icon(one.icon), make('span', null, one.name), make('small', null, one.about))))
    this.note.textContent = !total ? 'No layer is called that on this page' : total > this.found.length ? `${this.found.length} of ${total.toLocaleString('en')}: type more to find the rest` : ''
    this.go(0)
  }

  /** The names of what holds a layer. */
  above(/** @type {number} */ at) {
    const layers = this.view.page?.head.layers
    const names = []
    for (let up = layers?.parent[at] ?? -1; layers && up >= 0; up = layers.parent[up]) names.unshift(layers.name[up])
    return names.length > 3 ? [names[0], '…', names[names.length - 1]].join(' / ') : names.join(' / ')
  }

  go(/** @type {number} */ at, scrolls = true) {
    this.list.children[this.at]?.removeAttribute('aria-selected')
    this.at = at
    const row = this.list.children[at]
    row?.setAttribute('aria-selected', 'true')
    if (scrolls) row?.scrollIntoView({ block: 'nearest' })
    this.input.setAttribute('aria-activedescendant', row ? row.id : '')
  }

  take(/** @type {number} */ at) {
    const one = this.found[at]
    if (!one) return
    this.close()
    one.run()
  }
}

/** Links that show a design to who has no key. */
export class Share {
  constructor(/** @type {string} */ design) {
    this.path = `/api/designs/${design}/shares`
    this.button = button('share', 'Share', () => {}, { className: 'share main', 'aria-haspopup': 'dialog' })
    this.button.setAttribute('popovertarget', 'share')
    this.links = make('ul')
    this.made = make('div', { className: 'made', hidden: true })
    this.wrong = make('p', { className: 'wrong', role: 'alert' })
    this.add = button('plus', 'Make a link', () => void this.create(), { className: 'main' })
    this.element = make('div', { id: 'share', className: 'menu sharing', popover: 'auto', role: 'dialog', 'aria-label': 'Share this design' },
      make('p', null, 'Whoever has a link sees this design, live. They change nothing and see no other.'), this.add, this.made, this.wrong, this.links)
    this.element.addEventListener('toggle', (event) => {
      if (/** @type {ToggleEvent} */ (event).newState !== 'open') return
      this.made.hidden = true
      this.add.focus()
      void this.run(() => this.refresh())
    })
  }

  async run(/** @type {() => Promise<void>} */ what) {
    this.wrong.textContent = ''
    try {
      await what()
    } catch (error) {
      this.wrong.textContent = words(error)
    }
  }

  async refresh() {
    const { shares } = await ask(this.path)
    this.links.replaceChildren(...shares.map((/** @type {{ id: string, at: number, by: string }} */ share) => {
      const end = button(null, 'End', () => void this.run(async () => {
        end.disabled = true
        await ask(`${this.path}/${share.id}`, { method: 'DELETE' }).finally(() => (end.disabled = false))
        if (this.last === share.id) this.made.hidden = true
        await this.refresh()
        this.add.focus()
      }), { className: 'plain', 'aria-label': `End the link of ${share.by}, ${ago(share.at)}`, title: 'Whoever watches by it is cut off' })
      return make('li', null, make('span', null, `Link of ${share.by}`), make('small', null, ago(share.at)), end)
    }))
  }

  create() {
    return this.run(async () => {
      this.add.disabled = true
      const { id, url } = await ask(this.path, { method: 'POST' }).finally(() => (this.add.disabled = false))
      this.last = id
      const done = make('span', { role: 'status' })
      const take = async () => (done.textContent = (await copy(url)) ? 'Copied. It is shown only now.' : 'Copy it now: it is not shown again.')
      const field = make('input', { type: 'text', readOnly: true, value: url, 'aria-label': 'The link', onfocus: () => field.select() })
      this.made.replaceChildren(make('div', { className: 'line' }, field, button(null, 'Copy', () => void take())), done)
      this.made.hidden = false
      await take()
      await this.refresh()
    })
  }
}
