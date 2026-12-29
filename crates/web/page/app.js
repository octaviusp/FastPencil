// @ts-check
// Which screen the address asks for: the designs, one of them, or who are you.

import { ask, button, icon, make, Refused, words, wordmark } from './kit.js'

/**
 * @typedef {{ name: string, role: 'view' | 'edit' | 'admin' | 'share', open?: boolean }} Me
 * @typedef {{ close: () => void }} Screen
 */

const app = /** @type {HTMLElement} */ (document.getElementById('app'))
/** @type {Screen | undefined} */
let screen
/** One that was asked for later is the one that shows. */
let turn = 0

/** Goes to an address of this page. */
export function go(/** @type {string} */ address) {
  history.pushState(null, '', address)
  void route()
}

/** Ends the screen shown, whose place `inside` takes. */
function show(/** @type {(Node | null)[]} */ ...inside) {
  screen?.close()
  screen = undefined
  app.replaceChildren(...inside.filter((part) => part !== null))
}

export async function route() {
  const own = ++turn
  const [, kind, id] = location.pathname.split('/')
  try {
    if (kind === 'd' && id) {
      // Who it is and what it is come together, and so does what draws it.
      const [me, design, { View }] = await Promise.all([ask('/api/me'), ask(`/api/designs/${encodeURIComponent(id)}`), import('./view.js')])
      if (own !== turn) return
      show()
      screen = new View(app, me, design)
      // For the tests, which say so before the page begins.
      if ('watching' in window) Object.assign(window, { view: screen })
      return
    }
    const me = await ask('/api/me')
    if (me.role === 'share') throw new Refused(401, '')
    const [{ designs }, { Home }] = await Promise.all([ask('/api/designs'), import('./home.js')])
    if (own !== turn) return
    show()
    screen = new Home(app, me, designs)
  } catch (error) {
    if (own !== turn) return
    if (error instanceof Refused && error.status === 401) signIn()
    else failed(error)
  }
}

/** Nothing can be shown, and why; the way on is under it. */
export function failed(/** @type {unknown} */ error) {
  document.title = 'FastPencil'
  const missing = error instanceof Refused && error.status === 404
  show(
    make('main', { className: 'alone' },
      wordmark(),
      make('h1', null, missing ? 'No design here' : 'It did not open'),
      make('p', { role: 'alert' }, words(error)),
      make('div', { className: 'ways' },
        button(null, 'Try again', () => void route(), { className: 'main' }),
        make('a', { className: 'quiet', href: '/' }, icon('home'), 'All designs')))
  )
}

export function signIn() {
  document.title = 'Sign in · FastPencil'
  const wrong = make('p', { id: 'wrong', className: 'wrong', role: 'alert' })
  const key = make('input', { type: 'password', name: 'key', id: 'key', autocomplete: 'current-password', placeholder: 'fp_', spellcheck: false, 'aria-describedby': 'wrong', required: true, oninput: () => tell('') })
  const enter = make('button', { className: 'main', type: 'submit' }, 'Sign in')
  const tell = (/** @type {string} */ said) => {
    wrong.textContent = said
    key.setAttribute('aria-invalid', String(!!said))
  }
  const send = async (/** @type {SubmitEvent} */ event) => {
    event.preventDefault()
    const given = key.value.trim()
    if (!given) return tell('Give a key: it begins with fp_')
    enter.disabled = true
    try {
      await ask('/api/login', { method: 'POST', json: { key: given } })
      await route()
    } catch (error) {
      tell(words(error))
      key.select()
    }
    enter.disabled = false
  }
  show(
    make('main', { className: 'sign' },
      make('img', { className: 'pencil', src: '/assets/pencil.svg', alt: '' }),
      wordmark(),
      make('h1', null, 'See the design', make('br'), 'as it is drawn'),
      make('form', { onsubmit: send, noValidate: true },
        make('label', { htmlFor: 'key' }, 'Your key'),
        make('div', { className: 'line' }, key, enter),
        wrong),
      make('p', { className: 'hint' }, 'No key yet? Whoever runs this server makes one with ', make('code', null, 'fastpencil keys new'), '.'))
  )
  key.focus()
}

/** Links within the page go without loading it again. */
document.addEventListener('click', (event) => {
  const link = event.target instanceof Element ? event.target.closest('a') : null
  if (!link || link.origin !== location.origin || event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || link.target || link.pathname.startsWith('/assets/')) return
  event.preventDefault()
  go(link.pathname + link.search)
})
addEventListener('popstate', () => void route())
void route()
