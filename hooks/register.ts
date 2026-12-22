import type { Register } from 'claude-code'

type File = { url: string; sha256: string; size: number }
type Release = { version: string; windows: File; macos: File; linux: File }

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await $.command.register({ name: 'widget', description: 'Open the floating list of active Claude chats' })
    await $.command.register({ name: 'widget-add', description: 'Put chats you removed from the widget back on it' })
    return next(e)
  })

  for (const command of ['widget', 'widget-add']) on('command.run', { command }, async $ => {
    try {
      const release: Release = JSON.parse(await $.fs.read(`${$.plugin.root}/launcher/release.json`))
      const { sysname } = await $.session.machine()
      const isWindows = sysname === 'Windows_NT'
      const { url, sha256, size } = isWindows ? release.windows : sysname === 'Darwin' ? release.macos : release.linux
      const config = (await $.env.get('CLAUDE_CONFIG_DIR')) ?? ''
      const script = isWindows
        ? ['powershell.exe', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', `${$.plugin.root}/launcher/launch.ps1`,
            '-Url', url, '-Sha256', sha256, '-Version', release.version, ...(config ? ['-ConfigDir', config] : [])]
        : ['/bin/sh', `${$.plugin.root}/launcher/launch.sh`, url, sha256, release.version, config]

      const run = async (...more: string[]) => {
        const { stdout, stderr } = await $.process.run([...script, ...more], { timeoutMs: 600_000 })
        const answer = stdout.trim().split('\n').at(-1)
        if (!answer) throw new Error(stderr.trim() || 'the launch script gave no answer.')
        return JSON.parse(answer)
      }

      if (!(await run(isWindows ? '-Status' : 'status')).installed) {
        await $.ui.toast(`Downloading the widget (one time, about ${Math.ceil(size / 1e6)} MB)…`, { timeoutMs: 15_000 })
      }
      const add = command === 'widget-add' ? [isWindows ? '-Add' : 'add'] : []
      return { text: (await run(...add)).text }
    } catch (error) {
      return { text: `Widget could not be opened: ${error instanceof Error ? error.message : String(error)}` }
    }
  })
}
