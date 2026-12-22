const { invoke } = window.__TAURI__.core
const list = document.getElementById('list')
const headline = document.getElementById('headline')
let shown
let press // the row under a held mouse button: { row, y, dragging }
let moves = 0
let turns = 0
let adding = false // `/widget-add`: the removed chats are listed instead

// Titles and details come from session files: always textContent, never innerHTML.
function el(tag, className, text) {
  const node = document.createElement(tag)
  node.className = className
  if (text !== undefined) node.textContent = text
  return node
}

// What is inside each sign is drawn by the style sheet.
const KINDS = {
  code: 'Claude Code in an app',
  terminal: 'Claude Code in a terminal',
  cowork: 'Cowork',
  remote: 'Claude Code on another computer',
  cloud: 'Claude Code in the cloud',
}

function row({ id, title, kind, status, need, detail, unread, parent, from }, depth) {
  const item = el('button', `row ${status} ${need ?? ''}${detail ? '' : ' single'}${unread ? ' unread' : ''}`)
  item.type = 'button'
  item.dataset.id = id
  item.dataset.depth = depth
  const mark = el('span', 'mark')
  mark.setAttribute('role', 'img')
  mark.setAttribute('aria-label', need ?? (status === 'holding' ? `waiting for another chat${unread ? ', finished something you have not opened' : ''}` : status))
  const sign = el('span', `kind ${kind}`)
  sign.setAttribute('role', 'img')
  sign.setAttribute('aria-label', KINDS[kind])
  sign.title = KINDS[kind]
  const drawing = document.getElementById(`sign-${kind}`)
  if (drawing) sign.append(drawing.content.cloneNode(true))
  item.append(mark, el('span', 'title', title), sign)
  if (detail) item.append(el('span', 'detail', detail))
  if (from && !parent) item.append(el('span', 'from', `from ${from}`))
  const entry = el('li', depth ? 'sub' : '')
  entry.style.setProperty('--depth', Math.min(depth, 3))
  if (from) {
    item.title = `Subchat of ${from}`
    item.setAttribute('aria-description', item.title)
  }
  const off = el('button', 'remove')
  off.type = 'button'
  off.title = 'Remove from the widget (/widget-add brings it back)'
  off.setAttribute('aria-label', `Remove ${title} from the widget`)
  entry.append(item, off)
  return entry
}

function removedRow({ id, title }) {
  const item = el('button', 'row back single')
  item.type = 'button'
  item.dataset.back = id
  item.setAttribute('aria-label', `Put ${title} back`)
  item.append(el('span', 'mark'), el('span', 'title', title))
  const entry = el('li', '')
  entry.append(item)
  return entry
}

function renderRemoved(removed) {
  headline.replaceChildren(el('span', 'count', removed.length), 'removed')
  const items = el('ul', 'rows')
  items.append(...removed.map(removedRow))
  const done = el('button', 'done', 'Done')
  done.type = 'button'
  const hint = removed.length ? 'Click a chat to put it back. It shows as soon as it is active.' : 'No chats are removed.'
  list.replaceChildren(el('p', 'note', hint), items, done)
}

// The line from a chat to its next subchat runs on past everything in between.
function connect(entries) {
  const open = new Set()
  for (const entry of entries.toReversed()) {
    const own = Math.min(depth(entry), 3)
    for (const level of [...open]) if (level > own) open.delete(level)
    for (const level of open) {
      const line = el('i', 'line')
      line.style.setProperty('--level', level)
      entry.append(line)
    }
    if (own) open.add(own)
  }
}

// What needs the person comes first, then what is running.
function summary(rows) {
  if (!rows.length) return []
  // A chat that waits for another is never alone: that one is counted.
  const top = ['waiting', 'finished', 'working'].find(status => rows.some(r => r.status === status))
  return [el('span', 'count', rows.filter(r => r.status === top).length), top]
}

function render({ recognised, version, rows, removed }) {
  if (adding) return renderRemoved(removed)
  headline.replaceChildren(...summary(rows))
  if (!recognised) {
    list.replaceChildren(el('p', 'note', `Can't read Claude's session data${version ? ` (Claude version ${version})` : ''}`))
  } else if (!rows.length) {
    list.replaceChildren(el('p', 'note', 'No active chats'))
  } else {
    const items = el('ul', 'rows')
    // A chat comes before its subchats.
    const depths = {}
    for (const r of rows) depths[r.id] = r.parent in depths ? depths[r.parent] + 1 : 0
    items.append(...rows.map(r => row(r, depths[r.id])))
    connect([...items.children])
    const top = list.scrollTop
    const focused = document.activeElement.dataset.id
    list.replaceChildren(items)
    list.scrollTop = top
    if (focused) rowFor(focused)?.focus({ preventScroll: true })
  }
}

const rowFor = id => [...list.querySelectorAll('.row')].find(r => r.dataset.id === id)

const depth = entry => +entry.firstChild.dataset.depth

// A chat's place in the list with those of its subchats.
function family(entry) {
  const all = [entry]
  for (let next = entry.nextElementSibling; next && depth(next) > depth(entry); next = next.nextElementSibling) all.push(next)
  return all
}

async function load() {
  const before = moves
  const turn = ++turns
  const result = await invoke('list').catch(() => ({ recognised: false, rows: [], removed: [] }))
  if (result.add) show(true)
  const next = JSON.stringify({ ...result, add: false })
  // A new list under a held button would lose the click or the drag.
  if (next !== shown && !press && before === moves && turn === turns) {
    render(result)
    shown = next
  }
}

function show(removed) {
  adding = removed
  shown = undefined
}

async function remove(entry) {
  const id = entry.firstChild.dataset.id
  const beside = entry.nextElementSibling ?? entry.previousElementSibling
  beside?.firstChild.focus()
  await invoke('remove', { id })
  load()
}

async function putBack(id) {
  await invoke('put_back', { id })
  load()
}

async function refresh() {
  await load()
  setTimeout(refresh, 2000)
}

async function open(row) {
  if (await invoke('open_chat', { id: row.dataset.id })) return
  setTimeout(() => (shown = undefined), 3000)
  row.replaceChildren(row.firstChild, el('span', 'title', "Can't find this chat's window"))
}

async function reorder() {
  moves++
  await invoke('reorder', { ids: [...list.querySelectorAll('.row')].map(r => r.dataset.id) })
  // A subchat dropped away from its chat goes back to it.
  shown = undefined
  load()
}

// The list holds the pointer, not the row: a row loses it when it moves in the page.
list.addEventListener('pointerdown', e => {
  const row = e.target.closest('.row')
  if (!row || adding || e.button !== 0) return
  list.setPointerCapture(e.pointerId)
  press = { row, y: e.clientY }
})
list.addEventListener('pointermove', e => {
  if (!press || (!press.dragging && Math.abs(e.clientY - press.y) < 5)) return
  press.dragging = true
  press.row.classList.add('dragging')
  const entry = press.row.parentElement
  const moving = (press.moving ??= family(entry))
  const next = [...entry.parentElement.children].find(other => {
    const { top, height } = other.getBoundingClientRect()
    return !moving.includes(other) && e.clientY < top + height / 2
  })
  if (next !== (moving.at(-1).nextElementSibling ?? undefined)) {
    for (const each of moving) entry.parentElement.insertBefore(each, next ?? null)
  }
  entry.scrollIntoView({ block: 'nearest' })
})
list.addEventListener('pointerup', e => {
  if (!press || press.dragging) return
  if (press.row.contains(document.elementFromPoint(e.clientX, e.clientY))) open(press.row)
})
list.addEventListener('lostpointercapture', () => {
  if (press?.dragging) {
    press.row.classList.remove('dragging')
    reorder()
  }
  press = undefined
})
list.addEventListener('click', e => {
  const button = e.target.closest('button')
  if (!button) return
  if (button.className === 'remove') remove(button.parentElement)
  else if (button.dataset.back) putBack(button.dataset.back)
  else if (button.className === 'done') {
    show(false)
    load()
  }
  // The mouse is handled above; a click on a chat without one comes from the keyboard or a screen reader.
  else if (e.detail === 0) open(button)
})
list.addEventListener('keydown', e => {
  const entry = e.target.closest('.row')?.parentElement
  if (!entry || adding || !e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
  e.preventDefault()
  const mine = family(entry)
  let other = e.key === 'ArrowUp' ? entry.previousElementSibling : mine.at(-1).nextElementSibling
  while (other && depth(other) > depth(entry)) other = other.previousElementSibling
  // Never past the chat it came from.
  if (!other || depth(other) !== depth(entry)) return
  if (e.key === 'ArrowUp') other.before(...mine)
  else family(other).at(-1).after(...mine)
  e.target.focus()
  reorder()
})

const grip = document.getElementById('grip')
let from
grip.addEventListener('pointerdown', e => {
  if (e.button !== 0) return
  grip.setPointerCapture(e.pointerId)
  from = { width: innerWidth - e.screenX, height: innerHeight - e.screenY }
})
grip.addEventListener('pointermove', e => {
  if (from) invoke('resize', { width: from.width + e.screenX, height: from.height + e.screenY })
})
grip.addEventListener('lostpointercapture', () => (from = undefined))

document.getElementById('close').addEventListener('click', () => invoke('close'))

const theme = document.getElementById('theme')
const dark = matchMedia('(prefers-color-scheme: dark)')
function nameTheme() {
  theme.title = dark.matches ? 'Light mode' : 'Dark mode'
  theme.setAttribute('aria-label', `Switch to ${theme.title.toLowerCase()}`)
}
dark.addEventListener('change', nameTheme)
nameTheme()
theme.addEventListener('click', () => invoke('set_theme', { dark: !dark.matches }))
refresh()
