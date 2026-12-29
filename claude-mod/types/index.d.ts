export type Item = {
  label: string
  done: boolean
  doneAt?: string
  detail?: string
  notes?: string
}

export type Closeout = {
  doneMeans?: string
  verified?: string
  deferred?: string
}

export type Checklist = {
  name?: string
  createdAt?: string
  spec?: string
  items: Item[]
  closeout?: Closeout
}

export type Summary = {
  id: string
  name: string
  done: number
  total: number
  isValid: boolean
  lastTick?: number
}

export type View = {
  path: string | null
  list: Checklist | null
  version: number
  error: string | null
  lists: Summary[]
}

declare module 'claude-code' {
  interface McpToolInputs {
    mcp__checklist__checklist: Record<string, unknown>
  }
  interface PluginState {
    checklist: {
      view: Shaped<View>
      expanded: Shaped<number | null>
      selected: Shaped<number>
    }
  }
}
