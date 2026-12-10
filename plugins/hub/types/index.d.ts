/** The compaction windows set when the session started, and the main loop's model and window last seen. */
export type Windows = {
  env?: number
  all?: number
  models: Record<string, number>
  mainModel?: string
  mainWindow?: number
}

/** Something a session left running in the background. */
export type Task = { id: string; kind: string; description: string; command?: string; started_ms?: number }

/** The main conversation's background tasks, and the ids of the ones agents started. */
export type Running = { tasks: Task[]; agentTasks: string[] }

declare module 'claude-code' {
  interface PluginState {
    hub: { windows: Windows; running: Running }
  }
}
