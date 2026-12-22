/** Tells the CSS of an element where the pointer is on it, from -1 to 1 each way. */
function tilt(event/*: { currentTarget: EventTarget | null; clientX: number; clientY: number }*/) {
  const element = event.currentTarget/*as HTMLElement*/
  const { left, top, width, height } = element.getBoundingClientRect()
  element.style.setProperty('--tilt-x', String(((event.clientX - left) / width) * 2 - 1))
  element.style.setProperty('--tilt-y', String(((event.clientY - top) / height) * 2 - 1))
}
