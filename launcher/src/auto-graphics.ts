import { applyPresetSettings } from './graphics-presets'
import { saveConfig } from './persistence'
import { state } from './state'
import type { Values } from './types'

let restoring = false

// Remove only values that match settings written by the former automatic modes.
const previousValues: Record<string, string[]> = {
  upscaler: ['dlss', 'fsr'], upscaler_mode: ['performance', 'balanced', 'quality', 'ultra performance'],
  texture_detail: ['full', '1 level down', '2 levels down'],
  draw_scale: ['20%', '50%', '70%', '80%', '100%'],
  crowd_density: ['0%', '40%', '50%', '75%', '100%'],
  traffic_density: ['0%', '40%', '50%', '75%', '100%'],
  lod_scale: ['default', '0.25'], grass_lod: ['0.25'],
  frame_generation: ['2x'], frame_generator: ['dlss', 'fsr'],
  frame_rate: ['unlimited'], frame_pacing: ['off'],
  ray_reconstruction: ['off'], raw_reflections: ['off'], full_reflections: ['off'],
  neural_rendering: ['off'], anisotropic_filtering: ['off'], texture_sharpness: ['off'],
  volumetrics_quality: ['low'], volumetrics_lighting_quality: ['low'],
  directional_shadow_quality: ['low'], local_shadow_quality: ['low'],
  reflection_quality: ['low'], mirror_quality: ['low'], shadow_grass_shadows: ['low'],
  shadow_long_shadows: ['off'], shadow_particle_shadows: ['off'], shadow_soft_shadows: ['low'],
  global_illumination_quality: ['low'], particle_quality: ['low'],
  motion_blur: ['off'], depth_of_field: ['off'], heat_haze: ['off'],
}

function previousRun(): boolean {
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i)
      if (!key || !/^JACKDANIELS\.autoGraphics\.(max\.v2|balanced\.v3|v1):/.test(key) ||
          localStorage.getItem(key) !== 'done') continue
      const values = JSON.parse(key.slice(key.indexOf(':') + 1)) as unknown[]
      if (values.at(-1) === state.config.paths.dataDir || values[3] === state.config.paths.dataDir) return true
    }
  } catch { /* Storage may be unavailable. */ }
  return false
}

export async function restoreJackDanielsGraphics(): Promise<void> {
  if (restoring || !state.settingsLoaded || state.process?.active || !previousRun()) return
  const marker = 'JACKDANIELS.jackdanielsDefaults.v1:' + state.config.paths.dataDir
  try { if (localStorage.getItem(marker) === 'done') return } catch { return }
  restoring = true
  const changes: Values = {}
  for (const [key, values] of Object.entries(previousValues)) {
    if (values.includes(state.values[key])) changes[key] = 'default'
  }
  const failure = state.lastSaveFailure
  try {
    if (state.config.launch.resolution === '1280x720') state.config.launch.resolution = 'default'
    state.config.launch.console = 'series-s'
    state.config.launch.asyncCompute = true
    state.config.launch.subrenderWorkers = 0
    await saveConfig()
    await applyPresetSettings(changes)
    if (state.lastSaveFailure === failure) {
      try { localStorage.setItem(marker, 'done') } catch { /* Storage may be unavailable. */ }
    }
  } finally { restoring = false }
}
