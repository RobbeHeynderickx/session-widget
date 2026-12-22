// Makes remote_test.bin: made-up chats, stored the way the desktop app's browser engine stores them.
// Run it with Node in this folder after changing the chats.
import { writeFileSync } from 'node:fs'
import { serialize } from 'node:v8'

// V8 writes a list that was made with gaps in another way, also when they are filled: the app has both.
const holey = items => Object.assign(new Array(items.length), items)
const chat = (id, title, more) => ({
  id: `session_${id}`,
  title,
  session_status: 'idle',
  lifecycle_status: 'active',
  environment_kind: 'bridge',
  worker_status: 'idle',
  connection_status: 'connected',
  status_bucket: 'completed',
  tags: ['remote-control-sdk', 'machine-id:other'],
  updated_at: '2027-01-15T07:00:00.123456Z',
  unread: false,
  post_turn_summary: { status_category: 'completed' },
  ...more,
})
const cloud = { environment_kind: 'anthropic_cloud', tags: [] }
const pages = data => ({ pages: [{ data, has_more: false, first_id: undefined, last_id: null }], pageParams: [undefined] })
const query = (key, data, dataUpdatedAt) => ({ queryKey: holey(key), state: { data, dataUpdatedAt, status: 'success' } })
const shared = chat('idle', 'Idle — één', {})
const chats = [
  chat('run', 'Running', { worker_status: 'running' }),
  chat('wait', 'Held up', { worker_status: 'requires_action' }),
  chat('ask', 'Asking', { metadata: { displayParentSessionId: 'session_off' }, status_bucket: 'blocked', post_turn_summary: { status_category: 'need_input' } }),
  chat('new', 'Unread', { unread: true, metadata: { displayParentSessionId: 'session_idle' } }),
  shared,
  chat('off', 'Computer off', { connection_status: 'disconnected', worker_status: 'running' }),
  chat('old', 'Archived', { session_status: 'archived' }),
  chat('mine', 'On this computer', { tags: ['machine-id:mine'] }),
  chat('cloud', 'Cloud at work', { ...cloud, worker_status: 'running', connection_status: 'disconnected' }),
  chat('rest', 'Cloud at rest', { ...cloud, connection_status: 'disconnected' }),
]
const task = (id, isRunning, unread) => ({ sessionId: `cse_${id}`, title: `Task ${id}`, isRunning, isArchived: false, liveStatus: isRunning ? 'running' : 'idle', lastActivityAt: 1799990000000, unread })
const cache = {
  timestamp: 1800000000000,
  clientState: {
    mutations: [],
    queries: [
      query(['something_else', { size: 1.5, big: 12n, when: new Date(0), map: new Map([['a', new Set([1])]]), gap: [1, , 3] }], [true, -5], 1),
      query(['sessions_api_list_sessions', { statuses: ['active'] }], pages(chats), 1799999990000),
      query(['sessions_api_list_sessions', {}], pages([shared, chat('run', 'Running, older news', {})]), 1799999000000),
      query(['cowork-remote-sessions', 'org', true], [task('busy', true, false), task('done', false, true), { ...task('ask', false, false), liveStatus: 'awaiting' }], 1799996400000),
    ],
  },
}

const data = serialize(cache)
const value = Buffer.concat([Buffer.from([0xff, 21, 0xfe]), Buffer.alloc(12), data])
const length = n => (n < 128 ? [n] : [(n & 127) | 128, ...length(n >>> 7)])
// Snappy without repeats: the size, then one long literal.
writeFileSync('remote_test.bin', Buffer.concat([Buffer.from([0xff, 17, 2, ...length(value.length), 61 << 2, (value.length - 1) & 255, (value.length - 1) >> 8]), value]))
