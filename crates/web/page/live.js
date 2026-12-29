// @ts-check
// What happens to a design while it is watched, and who else does.

import { ask, Refused } from './kit.js'

/**
 * @typedef {{ id: string, name: string, role: string, page: string | null, x: number | null, y: number | null }} Person
 * @typedef {{ version: number, by: string, who: string | null, layers: string[] }} News
 * @typedef {'live' | 'away' | 'full'} State
 */

/** The server forgets who says nothing for 30 s. */
const PULSE = 15000
/** Ten places a second are enough for a pointer that glides between them. */
const PACE = 100

const random = () => [...crypto.getRandomValues(new Uint8Array(12))].map((byte) => byte.toString(16).padStart(2, '0')).join('')

export class Live {
  /**
   * @param {string} design
   * @param {{ news: (news: News) => void, people: (others: Person[]) => void, state: (state: State) => void, ended: (error: Refused) => void }} tell
   */
  constructor(design, tell) {
    this.path = `/api/designs/${design}`
    this.tell = tell
    this.id = random()
    /** @type {Person[]} */
    this.others = []
    /** @type {{ page: string | null, x: number | null, y: number | null }} */
    this.at = { page: null, x: null, y: null }
    this.tries = 0
    this.sent = 0
    this.closed = false
    this.seen = () => (document.hidden ? this.leave() : this.join())
    this.gone = () => this.leave()
    document.addEventListener('visibilitychange', this.seen)
    addEventListener('pagehide', this.gone)
    addEventListener('pageshow', this.seen)
    this.seen()
  }

  /** Begins to listen, unless nobody looks at this page. */
  join() {
    if (this.closed || this.source || document.hidden) return
    clearTimeout(this.again)
    const source = new EventSource(`${this.path}/live`)
    this.source = source
    const hear = (/** @type {string} */ name, /** @type {(data: any) => void} */ take) =>
      source.addEventListener(name, (event) => {
        if (this.source !== source) return
        try {
          take(JSON.parse(event.data))
        } catch (error) {
          console.warn(`A message of the server was not understood: ${error}`)
        }
      })
    hear('version', (news) => {
      this.tries = 0
      this.tell.state('live')
      this.tell.news(news)
    })
    hear('here', ({ people }) => {
      const met = this.others.length
      this.others = people.filter((/** @type {Person} */ person) => person.id !== this.id)
      this.tell.people(this.others)
      // Whoever comes sees where this pointer is.
      if (!met && this.others.length) this.point()
    })
    source.onerror = () => {
      if (this.source !== source) return
      this.tell.state('away')
      // While it is only cut off the browser connects again by itself.
      if (source.readyState === EventSource.CLOSED) void this.retry()
    }
    this.pulse()
  }

  /** The server said no: why is asked in words, as the stream does not tell. */
  async retry() {
    this.drop()
    let wait = Math.min(1000 * 2 ** this.tries++, 30000) * (0.75 + Math.random() / 2)
    try {
      const answer = await fetch(`${this.path}/here`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id: this.id, ...this.at }) })
      if (this.closed) return
      if (answer.status === 401 || answer.status === 404) return this.tell.ended(new Refused(answer.status, (await answer.json().catch(() => null))?.error ?? 'This design is not shown to you any more'))
      if (answer.status === 429) {
        this.tell.state('full')
        wait = Math.max(wait, 20000)
      }
    } catch {
      // It does not answer at all: that is what waiting is for.
    }
    if (!this.closed) this.again = window.setTimeout(() => this.join(), wait)
  }

  drop() {
    this.source?.close()
    this.source = undefined
    clearInterval(this.beat)
    clearTimeout(this.next)
    this.next = undefined
  }

  /** Nobody looks: the others see this one go. */
  leave() {
    if (this.source) {
      this.drop()
      navigator.sendBeacon(`${this.path}/here`, new Blob([JSON.stringify({ id: this.id, gone: true })], { type: 'application/json' }))
    }
    clearTimeout(this.again)
  }

  pulse() {
    clearInterval(this.beat)
    this.beat = window.setInterval(() => this.send(), PULSE)
    this.send()
  }

  send() {
    this.sent = performance.now()
    // One that is lost is made up for by the next.
    ask(`${this.path}/here`, { method: 'POST', json: { id: this.id, ...this.at } }).catch(() => {})
  }

  /** Says where the pointer is, at its pace, and only while somebody else is there to see it. */
  point(at = this.at) {
    const turned = at.page !== this.at.page
    this.at = at
    if (!this.source || this.next || !(this.others.length || turned)) return
    this.next = window.setTimeout(() => {
      this.next = undefined
      this.send()
    }, Math.max(this.sent + PACE - performance.now(), 0))
  }

  close() {
    this.leave()
    this.closed = true
    document.removeEventListener('visibilitychange', this.seen)
    removeEventListener('pagehide', this.gone)
    removeEventListener('pageshow', this.seen)
  }
}
