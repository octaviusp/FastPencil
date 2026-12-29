// @ts-check
// What every screen is made of: elements, icons, requests to the server, and times.

/** The icons of the app, `crates/app/src/icons.rs`: seven by seven cells. */
const CELLS = {
  frame: '##...##|#.....#|.......|.......|.......|#.....#|##...##',
  rect: '#######|#.....#|#.....#|#.....#|#.....#|#.....#|#######',
  ellipse: '..###..|.#...#.|#.....#|#.....#|#.....#|.#...#.|..###..',
  text: '#######|#..#..#|...#...|...#...|...#...|...#...|..###..',
  component: '...#...|..#.#..|.#.#.#.|#.#.#.#|.#.#.#.|..#.#..|...#...',
  instance: '...#...|..#.#..|.#...#.|#.....#|.#...#.|..#.#..|...#...',
  search: '.###...|#...#..|#...#..|#...#..|.###...|.....#.|......#',
  plus: '.......|...#...|...#...|.#####.|...#...|...#...|.......',
  minus: '.......|.......|.......|.#####.|.......|.......|.......',
  close: '.......|.#...#.|..#.#..|...#...|..#.#..|.#...#.|.......',
  copy: '#####..|#...#..|#.#####|#.#...#|###...#|..#...#|..#####',
  pages: '..#####|.......|.#####.|.......|#####..|.......|.......',
  vector: '....###|....#.#|..#####|.#.....|###....|#.#....|###....',
  group: '##.#.##|#.....#|..###..|#.###.#|..###..|#.....#|##.#.##',
  home: '...#...|..#.#..|.#...#.|#.....#|.#...#.|.#...#.|.#####.',
  share: '.....##|.....##|..##...|##.....|..##...|.....##|.....##',
  check: '.......|......#|.....#.|#...#..|.#.#...|..#....|.......',
  play: '.#.....|.###...|.#####.|.######|.#####.|.###...|.#.....',
  cursor: '#......|##.....|###....|####...|#####..|###....|#..#...',
}
/** @typedef {keyof typeof CELLS} Icon */

/** FASTPENCIL in cells: five rows of four a letter, as `docs/page.js` has it. */
const LETTERS = [1019528, 1023897, 1019679, 1009254, 1023880, 1019535, 647097, 1017999, 419430, 559247]

const SVG = 'http://www.w3.org/2000/svg'

function drawing(/** @type {string} */ path, /** @type {number} */ width, /** @type {number} */ height) {
  const svg = document.createElementNS(SVG, 'svg')
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`)
  svg.setAttribute('aria-hidden', 'true')
  const shape = document.createElementNS(SVG, 'path')
  shape.setAttribute('d', path)
  svg.append(shape)
  return svg
}

export function icon(/** @type {Icon} */ name) {
  const path = CELLS[name].split('|').flatMap((row, y) => [...row.matchAll(/#+/g)].map((run) => `M${run.index} ${y}h${run[0].length}v1h-${run[0].length}z`))
  const svg = drawing(path.join(''), 7, 7)
  svg.classList.add('icon')
  return svg
}

export function wordmark() {
  let path = ''
  LETTERS.forEach((letter, at) => {
    // The I is two cells wide, in the middle of its four.
    const [from, skip] = at === 8 ? [40, 1] : at === 9 ? [43, 0] : [at * 5, 0]
    for (let cell = 0; cell < 20; cell++) if ((letter >> (19 - cell)) & 1) path += `M${from + (cell % 4) - skip} ${Math.floor(cell / 4)}h1v1h-1z`
  })
  const svg = drawing(path, 47, 5)
  svg.classList.add('wordmark')
  svg.setAttribute('role', 'img')
  svg.setAttribute('aria-label', 'FastPencil')
  svg.removeAttribute('aria-hidden')
  return svg
}

/**
 * An element. Text always goes in as text: names come from people and files.
 * @template {keyof HTMLElementTagNameMap} T
 * @param {T} tag
 * @param {Record<string, any> | null} [has] properties, `on…` listeners, and attributes with a dash or `role`
 * @param {...(Node | string | null | undefined | false)} inside
 * @returns {HTMLElementTagNameMap[T]}
 */
export function make(tag, has, ...inside) {
  const element = document.createElement(tag)
  for (const [name, value] of Object.entries(has ?? {})) {
    if (value === undefined) continue
    if (name.startsWith('on')) element.addEventListener(name.slice(2), value)
    else if (name.includes('-') || name === 'role' || name === 'popover') element.setAttribute(name, value)
    else /** @type {any} */ (element)[name] = value
  }
  element.append(...inside.filter((part) => part !== null && part !== undefined && part !== false))
  return element
}

/** A button with an icon, and words that a narrow window drops. */
export function button(/** @type {Icon | null} */ name, /** @type {string} */ words, /** @type {(event: MouseEvent) => void} */ onclick, /** @type {Record<string, any>} */ has = {}) {
  return make('button', { type: 'button', title: words, 'aria-label': words, ...has, onclick }, name && icon(name), !has.bare && make('span', null, words))
}

/** Tells who does not see it, and shows it for a moment where it says something new. */
export function say(/** @type {string} */ words, shown = true) {
  const place = /** @type {HTMLElement} */ (document.getElementById('said'))
  place.textContent = words
  place.classList.toggle('shown', shown && !!words)
  clearTimeout(quiet)
  quiet = window.setTimeout(() => place.classList.remove('shown'), 2600)
}
let quiet = 0

/** An answer that is no: its words are the server's, made to be read. */
export class Refused extends Error {
  constructor(/** @type {number} */ status, /** @type {string} */ words) {
    super(words)
    this.status = status
  }
}

/** @returns {Promise<any>} */
export async function ask(/** @type {string} */ path, /** @type {RequestInit & { json?: unknown }} */ { json, ...how } = {}) {
  const body = json === undefined ? how.body : JSON.stringify(json)
  const headers = json === undefined ? how.headers : { 'Content-Type': 'application/json' }
  let answer
  try {
    answer = await fetch(path, { ...how, body, headers })
  } catch (error) {
    if (how.signal?.aborted) throw error
    throw new Refused(0, 'The server does not answer: check the connection and try again')
  }
  if (answer.status === 204) return null
  const said = await answer.json().catch(() => null)
  if (!answer.ok) throw new Refused(answer.status, said?.error ?? `The server answered ${answer.status}: try again in a moment`)
  if (said === null) throw new Refused(answer.status, 'The server gave an answer that is no FastPencil: check the address')
  return said
}

/** What an error says to a person. */
export const words = (/** @type {unknown} */ error) => (error instanceof Error ? error.message : String(error))

/** `now`, `4 min ago`, `2 h ago`, `3 days ago`, then the day. */
export function ago(/** @type {number} */ then) {
  const minutes = Math.floor((Date.now() - then) / 60000)
  if (minutes < 1) return 'now'
  if (minutes < 60) return `${minutes} min ago`
  if (minutes < 60 * 24) return `${Math.floor(minutes / 60)} h ago`
  const days = Math.floor(minutes / 60 / 24)
  if (days < 7) return days === 1 ? 'yesterday' : `${days} days ago`
  const date = new Date(then)
  return date.toLocaleDateString('en', { day: 'numeric', month: 'short', year: date.getFullYear() === new Date().getFullYear() ? undefined : 'numeric' })
}

export const many = (/** @type {number} */ count, /** @type {string} */ one) => `${count.toLocaleString('en')} ${one}${count === 1 ? '' : 's'}`

const AGENTS = ['#c6f432', '#35d6ff', '#ff7a3d', '#a98bff', '#ffd23f', '#ff7ab8', '#2fe6a8', '#7fa6ff', '#ffae94', '#e58cff', '#9fd8c8', '#d9b25f']

/** The color of an agent: its own, wherever its name is said. */
export function colorOf(/** @type {string} */ name) {
  let sum = 0x811c9dc5
  for (let at = 0; at < name.length; at++) sum = Math.imul(sum ^ name.charCodeAt(at), 0x01000193)
  return AGENTS[(sum >>> 0) % AGENTS.length]
}

/** To the clipboard, also where the page did not come over https and has no such thing. */
export async function copy(/** @type {string} */ text) {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    const held = document.activeElement
    const place = make('textarea', { value: text, className: 'unseen', readOnly: true })
    ;(document.querySelector('dialog[open]') ?? document.body).append(place)
    place.select()
    const done = document.execCommand('copy')
    place.remove()
    if (held instanceof HTMLElement) held.focus()
    return done
  }
}

/** Whether less should move: asked each time, as it may change. */
const still = matchMedia('(prefers-reduced-motion: reduce)')
export const calm = () => still.matches
