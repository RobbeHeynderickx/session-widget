import type { CommandRunInput, On } from 'claude-code'
import { expect, mock, test } from 'claude-code/testing'

const RELEASE = JSON.stringify({
  version: '1.2.3',
  windows: { url: 'https://x/w.exe', sha256: 'aa', size: 4_300_000 },
  macos: { url: 'https://x/m.zip', sha256: 'bb', size: 8_900_000 },
  linux: { url: 'https://x/l', sha256: 'cc', size: 4_100_000 },
})

const WIDGET: CommandRunInput = {
  command: 'widget',
  args: '',
  origin: { kind: 'composer' },
  presentation: { isFullscreen: false, columns: 80 },
}

/** Stands in for the machine; returns the commands run and the toasts shown. */
function machine(on: On, sysname: string, env: Record<string, string>, isInstalled: boolean, launch: string | Error) {
  const ran: string[][] = []
  const toasts: string[] = []
  mock.env(on, env)
  on('session.machine', () => ({ value: { sysname, release: '', machine: 'x86_64', packageManagers: [], runtimes: [] } }))
  on('fs.read', () => ({ value: RELEASE }))
  on('ui.toast', (_, e) => {
    toasts.push(e.text)
    return { value: undefined }
  })
  on('process.run', (_, { argv }) => {
    ran.push([...argv])
    const isStatus = /status$/i.test(argv.at(-1)!)
    if (!isStatus && launch instanceof Error) throw launch
    const stdout = isStatus ? `noise\n{"installed":${isInstalled}}\r\n` : `noise\n${launch}\r\n`
    return { value: { exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false } }
  })
  return { ran, toasts }
}

const OPENED = '{"ok":true,"text":"Widget opened."}'

test('on Windows it runs the PowerShell script and relays its text', async ($, on) => {
  const { ran, toasts } = machine(on, 'Windows_NT', { CLAUDE_CONFIG_DIR: 'D:\\my claude' }, true, OPENED)
  expect((await $.command.run(WIDGET)).text).toBe('Widget opened.')
  expect(toasts).toEqual([])
  const launch = ran[1]!
  expect(launch[0]).toBe('powershell.exe')
  expect(launch.some(a => a.endsWith('/launcher/launch.ps1'))).toBe(true)
  expect(launch.slice(-8)).toEqual(['-Url', 'https://x/w.exe', '-Sha256', 'aa', '-Version', '1.2.3', '-ConfigDir', 'D:\\my claude'])
})

test('on macOS it runs the shell script', async ($, on) => {
  const { ran } = machine(on, 'Darwin', {}, true, OPENED)
  expect((await $.command.run(WIDGET)).text).toBe('Widget opened.')
  expect(ran[1]![0]).toBe('/bin/sh')
  expect(ran[1]!.slice(-4)).toEqual(['https://x/m.zip', 'bb', '1.2.3', ''])
})

test('on Linux it runs the same script with the Linux download', async ($, on) => {
  const { ran } = machine(on, 'Linux', {}, true, OPENED)
  expect((await $.command.run(WIDGET)).text).toBe('Widget opened.')
  expect(ran[1]![0]).toBe('/bin/sh')
  expect(ran[1]!.slice(-4)).toEqual(['https://x/l', 'cc', '1.2.3', ''])
})

test('widget-add asks for the removed chats, once the widget is there', async ($, on) => {
  const windows = machine(on, 'Windows_NT', {}, true, OPENED)
  await $.command.run({ ...WIDGET, command: 'widget-add' })
  expect(windows.ran.map(argv => argv.at(-1))).toEqual(['-Status', '-Add'])
})

test('widget-add does the same on macOS', async ($, on) => {
  const { ran } = machine(on, 'Darwin', {}, true, OPENED)
  await $.command.run({ ...WIDGET, command: 'widget-add' })
  expect(ran.map(argv => argv.at(-1))).toEqual(['status', 'add'])
})

test('the first run says it is downloading, with the real size', async ($, on) => {
  const { toasts } = machine(on, 'Windows_NT', {}, false, '{"ok":true,"text":"Widget installed and opened."}')
  expect((await $.command.run(WIDGET)).text).toBe('Widget installed and opened.')
  expect(toasts).toEqual(['Downloading the widget (one time, about 5 MB)…'])
})

test('a script that cannot run is reported, not swallowed', async ($, on) => {
  machine(on, 'Darwin', {}, true, new Error('spawn failed'))
  const { text } = await $.command.run(WIDGET)
  expect(text!.startsWith('Widget could not be opened: ')).toBe(true)
})
