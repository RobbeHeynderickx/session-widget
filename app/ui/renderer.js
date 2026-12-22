const { invoke } = window.__TAURI__.core
const list = document.getElementById('list')
const headline = document.getElementById('headline')
let shown
let press // the row under a held mouse button: { row, y, dragging }
let moves = 0

// Titles and details come from session files: always textContent, never innerHTML.
function el(tag, className, text) {
  const node = document.createElement(tag)
  node.className = className
  if (text !== undefined) node.textContent = text
  return node
}

// What is inside each sign is drawn by the style sheet.
const KINDS = { code: 'Claude Code in an app', terminal: 'Claude Code in a terminal', cowork: 'Cowork' }

function row({ id, title, kind, status, need, detail }) {
  const item = el('button', `row ${status} ${need ?? ''}${status === 'idle' || !detail ? ' single' : ''}`)
  item.type = 'button'
  item.dataset.id = id
  const mark = el('span', 'mark')
  mark.setAttribute('role', 'img')
  mark.setAttribute('aria-label', need ?? status)
  const sign = el('span', `kind ${kind}`)
  sign.setAttribute('role', 'img')
  sign.setAttribute('aria-label', KINDS[kind])
  sign.title = KINDS[kind]
  item.append(mark, el('span', 'title', title), sign)
  if (status === 'idle') item.append(el('span', 'idle-label', 'idle'))
  else if (detail) item.append(el('span', 'detail', detail))
  const entry = el('li', '')
  entry.append(item)
  return entry
}

// What needs the person comes first, then what is running.
function summary(rows) {
  if (!rows.length) return []
  const top = ['waiting', 'finished', 'working', 'idle'].find(status => rows.some(r => r.status === status))
  return [el('span', 'count', rows.filter(r => r.status === top).length), top]
}

function render({ recognised, version, rows }) {
  headline.replaceChildren(...summary(rows))
  if (!recognised) {
    list.replaceChildren(el('p', 'note', `Can't read Claude's session data${version ? ` (Claude version ${version})` : ''}`))
  } else if (!rows.length) {
    list.replaceChildren(el('p', 'note', 'No Claude sessions running'))
  } else {
    const items = el('ul', 'rows')
    items.append(...rows.map(row))
    const top = list.scrollTop
    const focused = document.activeElement.dataset.id
    list.replaceChildren(items)
    list.scrollTop = top
    if (focused) rowFor(focused)?.focus({ preventScroll: true })
  }
}

const rowFor = id => [...list.querySelectorAll('.row')].find(r => r.dataset.id === id)

async function refresh() {
  const before = moves
  const result = await invoke('list').catch(() => ({ recognised: false, rows: [] }))
  const next = JSON.stringify(result)
  // A new list under a held button would lose the click or the drag.
  if (next !== shown && !press && before === moves) {
    render(result)
    shown = next
  }
  setTimeout(refresh, 2000)
}

async function open(row) {
  if (await invoke('open_chat', { id: row.dataset.id })) return
  setTimeout(() => (shown = undefined), 3000)
  row.replaceChildren(row.firstChild, el('span', 'title', "Can't find this chat's window"))
}

function reorder() {
  moves++
  invoke('reorder', { ids: [...list.querySelectorAll('.row')].map(r => r.dataset.id) })
}

// The list holds the pointer, not the row: a row loses it when it moves in the page.
list.addEventListener('pointerdown', e => {
  const row = e.target.closest('.row')
  if (!row || e.button !== 0) return
  list.setPointerCapture(e.pointerId)
  press = { row, y: e.clientY }
})
list.addEventListener('pointermove', e => {
  if (!press || (!press.dragging && Math.abs(e.clientY - press.y) < 5)) return
  press.dragging = true
  press.row.classList.add('dragging')
  const entry = press.row.parentElement
  const next = [...entry.parentElement.children].find(other => {
    const { top, height } = other.getBoundingClientRect()
    return other !== entry && e.clientY < top + height / 2
  })
  if (next !== (entry.nextElementSibling ?? undefined)) entry.parentElement.insertBefore(entry, next ?? null)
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
// The mouse is handled above; a click without one comes from the keyboard or a screen reader.
list.addEventListener('click', e => {
  const row = e.target.closest('.row')
  if (row && e.detail === 0) open(row)
})
list.addEventListener('keydown', e => {
  const entry = e.target.closest('.row')?.parentElement
  if (!entry || !e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
  e.preventDefault()
  if (e.key === 'ArrowUp') entry.previousElementSibling?.before(entry)
  else entry.nextElementSibling?.after(entry)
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
refresh()
