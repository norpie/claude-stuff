/** The compaction windows set when the session started, and the main loop's model and window last seen. */
export type Windows = {
  env?: number
  all?: number
  models: Record<string, number>
  mainModel?: string
  mainWindow?: number
}

declare module 'claude-code' {
  interface PluginState {
    'self-compact': { windows: Windows }
  }
}
