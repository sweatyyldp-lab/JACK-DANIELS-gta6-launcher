import { invoke } from '@tauri-apps/api/core'
import { changePath } from './paths'
import { state } from './state'

let watching = false
let checking = false

// Detect files copied beside the launcher while the setup screen is open.
export function watchLocalInstallation(): void {
  if (watching || state.config.linux) return
  watching = true
  const check = async () => {
    if (checking || state.ready || state.setupBusy || state.starting || state.process?.active ||
        state.updateInstalling || state.editingProfile) return
    checking = true
    try {
      const [game, core] = await invoke<[string | null, string | null]>('detect_local_installation', { gameDir: state.config.paths.gameDir || null })
      if (core && state.pathStates.jackdanielsExe.state !== 'ok') await changePath('jackdanielsExe', core)
      if (game && state.pathStates.gameDir.state !== 'ok') await changePath('gameDir', game)
    } catch { /* The folder picker remains available. */ }
    finally { checking = false }
  }
  void check()
  window.setInterval(() => { void check() }, 3000)
}
