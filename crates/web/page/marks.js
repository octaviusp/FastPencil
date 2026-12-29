// @ts-check
// What lies over the canvas and is not the design: names of boards, what is selected, what an
// agent just changed, and the pointers of the others. White is a person, color is an agent.

import { button, icon, make } from './kit.js'
import { joined } from './view.js'

/** How long what was changed stays marked, in ms. */
const MARKED = 2600
/** At most so many layers are marked one by one: more than that is seen as one. */
const EACH = 40
/** How long a pointer takes to where it was last said to be. */
const WAY = 120

export class Marks {
  /** @type {import('./core.js').Head | undefined} */ head
  /** The size of the card, measured when what it says changes. @type {number[] | undefined} */ wide

  /** @param {import('./view.js').View} view */
  constructor(view) {
    this.view = view
    this.names = make('div', { className: 'names' })
    this.over = make('i', { className: 'over' })
    this.frame = make('div', { className: 'chosen' }, make('i'), make('i'), make('i'), make('i'))
    this.title = make('strong')
    this.size = make('span')
    this.id = make('code')
    this.play = button('play', 'Play', () => view.replay(), { title: 'Play what moves in it (P)' })
    this.card = make('div', { className: 'card', role: 'group', 'aria-label': 'Selected layer', hidden: true },
      this.title, this.size, this.id, this.play, button('copy', 'Copy id', () => void view.copyId(), { title: 'Copy the id, for the CLI or an agent' }))
    this.work = make('div', { className: 'work' })
    this.hands = make('div', { className: 'hands', 'aria-hidden': 'true' })
    this.element = make('div', { className: 'marks' }, this.names, this.over, this.work, this.frame, this.hands, this.card)
    /** @type {HTMLElement[]} */
    this.pool = []
    /** The layers that lie on the page itself. @type {number[]} */
    this.boards = []
    /** @type {{ element: HTMLElement, box: number[] }[]} */
    this.changes = []
    this.until = 0
    /** @type {Map<string, { element: HTMLElement, name: string, page: string | null, from: number[], to: number[], since: number }>} */
    this.others = new Map()
  }

  /** The marks of another page, or of another version of it. */
  take(/** @type {import('./core.js').Head} */ head) {
    this.head = head
    this.boards = []
    const { end, hidden } = head.layers
    for (let at = 0; at < end.length; at = end[at]) if (!hidden[at]) this.boards.push(at)
    this.changed([], '', '')
    this.select()
  }

  box(/** @type {number} */ at) {
    return /** @type {import('./core.js').Head} */ (this.head).layers.box.slice(at * 4, at * 4 + 4)
  }

  select() {
    const { head, view } = this
    const at = view.selected
    this.card.hidden = at === null
    if (at === null || !head) return
    const [x0, y0, x1, y1] = this.box(at)
    const side = (/** @type {number} */ value) => String(Math.round(value * 10) / 10)
    this.title.textContent = head.layers.name[at] || head.layers.kind[at]
    this.size.textContent = `${side(x1 - x0)} × ${side(y1 - y0)}`
    this.id.textContent = head.layers.id[at]
    this.play.hidden = !view.page?.moves
    this.wide = undefined
  }

  /** Marks what was just changed, for a moment. */
  changed(/** @type {number[][]} */ boxes, /** @type {string} */ color, /** @type {string} */ name) {
    if (boxes.length > EACH) boxes = [/** @type {number[]} */ (joined(boxes))]
    this.changes = boxes.map((box, at) => ({ box, element: make('i', null, !at && make('b', null, name)) }))
    this.work.style.setProperty('--agent', color)
    this.work.replaceChildren(...this.changes.map(({ element }) => element))
    this.until = performance.now() + MARKED
  }

  /** Who else is here, and where. */
  people(/** @type {import('./live.js').Person[]} */ people) {
    const now = performance.now()
    for (const [id, other] of this.others) {
      if (people.some((person) => person.id === id && person.x !== null)) continue
      other.element.remove()
      this.others.delete(id)
    }
    for (const { id, name, page, x, y } of people) {
      if (x === null || y === null) continue
      let other = this.others.get(id)
      if (!other) {
        other = { element: make('div', null, icon('cursor'), make('span', null, name)), name, page, from: [x, y], to: [x, y], since: 0 }
        this.others.set(id, other)
        this.hands.append(other.element)
      }
      if (other.to[0] !== x || other.to[1] !== y || other.page !== page) {
        // From where it is by now; on another page, at once.
        other.from = other.page === page ? this.where(other, now) : [x, y]
        Object.assign(other, { page, to: [x, y], since: now })
      }
    }
  }

  where(/** @type {{ from: number[], to: number[], since: number }} */ { from, to, since }, /** @type {number} */ now) {
    const part = Math.min((now - since) / WAY, 1)
    return [from[0] + (to[0] - from[0]) * part, from[1] + (to[1] - from[1]) * part]
  }

  /** Puts everything where the camera has it. Whether something goes on by itself. */
  draw(/** @type {number} */ now) {
    const { view, head } = this
    const { x, y, zoom } = view.camera
    const { clientWidth: width, clientHeight: height } = view.place
    const lie = (/** @type {number[]} */ box) => [box[0] * zoom + x, box[1] * zoom + y, box[2] * zoom + x, box[3] * zoom + y]
    const put = (/** @type {HTMLElement} */ element, /** @type {number[]} */ [x0, y0, x1, y1], /** @type {number} */ room) => {
      // Edges far outside are cut: a layer may be larger than a browser can lay out.
      const [left, top] = [Math.max(x0 - room, -100), Math.max(y0 - room, -100)]
      element.style.transform = `translate(${left}px, ${top}px)`
      element.style.width = `${Math.max(Math.min(x1 + room, width + 100) - left, 0)}px`
      element.style.height = `${Math.max(Math.min(y1 + room, height + 100) - top, 0)}px`
    }

    let used = 0
    if (head) {
      for (const at of this.boards) {
        const [x0, y0, x1] = lie(this.box(at))
        if (x1 - x0 < 36 || x1 < 0 || x0 > width || y0 < 0 || y0 > height + 24 || used >= 200) continue
        const name = (this.pool[used] ??= this.names.appendChild(make('button', { type: 'button', tabIndex: -1, onclick: (/** @type {any} */ event) => (view.select(Number(event.currentTarget.dataset.at)), view.canvas.focus()) })))
        used++
        const text = head.layers.name[at]
        if (name.textContent !== text) name.textContent = text
        name.dataset.at = String(at)
        name.hidden = false
        name.style.transform = `translate(${Math.round(x0)}px, ${Math.round(y0 - 26)}px)`
        name.style.maxWidth = `${x1 - x0}px`
      }
    }
    for (let rest = used; rest < this.pool.length && !this.pool[rest].hidden; rest++) this.pool[rest].hidden = true

    const { selected } = view
    const hovered = view.hovered ?? null
    this.over.hidden = !head || hovered === null || hovered === selected
    if (head && hovered !== null) put(this.over, lie(this.box(hovered)), 1)
    this.frame.hidden = !head || selected === null
    if (head && selected !== null) {
      const box = lie(this.box(selected))
      put(this.frame, box, 3)
      this.wide ??= [this.card.offsetWidth, this.card.offsetHeight]
      const [w, h] = this.wide
      const left = Math.min(Math.max((box[0] + box[2] - w) / 2, 12), Math.max(width - w - 12, 12))
      const low = height - 64 - h - 12
      const top = box[3] + 14 <= low ? Math.max(box[3] + 14, 56) : box[1] - h - 34 >= 56 && box[1] < low ? box[1] - h - 34 : low
      this.card.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`
    }

    const left = this.until - now
    this.work.hidden = left <= 0
    if (left > 0) {
      this.work.style.opacity = String(Math.min(left / 600, 1))
      for (const { element, box } of this.changes) put(element, lie(box), 2)
    }

    let moves = left > 0 && this.changes.length > 0
    for (const other of this.others.values()) {
      other.element.hidden = other.page !== view.shown
      if (other.element.hidden) continue
      const [px, py] = this.where(other, now)
      const [cx, cy] = [px * zoom + x, py * zoom + y]
      other.element.style.transform = `translate(${cx}px, ${cy}px)`
      moves ||= now - other.since < WAY
    }
    return moves
  }
}
