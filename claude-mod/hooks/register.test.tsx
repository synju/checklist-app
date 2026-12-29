import { expect, mock, test } from 'claude-code/testing'

import { pressKey } from './register'

const DIR = '/home/u/.local/share/claude-checklists/Apps-Shop'
const FILE = `${DIR}/add-export.json`
const PANE = {
  plugin: 'checklist',
  component: 'Pane',
  requestId: 'checklist',
  props: {
    title: 'Checklist',
    isFocused: false,
    bodyColumns: 60,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 20 },
    view: {},
  },
} as const

type Files = Map<string, { text: string; version: number }>

async function start($: any, on: any) {
  const files: Files = new Map()
  const hooks = { beforeWrite: () => {} }
  const clock = mock.clock(on)
  mock.env(on, { HOME: '/home/u' })
  on('session.root', () => ({ value: '/work/Apps/Shop' }))
  on('session.start', (_: any, e: any) => ({ cwd: e.cwd }))
  on('command.register', () => ({ value: { command: 'checklist' } }))
  on('tool.register', () => ({ value: { tool: 'mcp__checklist__checklist' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('ui.panes', () => ({ value: [{ id: 'checklist', title: 'Checklist' }] }))
  on('ui.toast', () => ({ value: undefined }))
  on('ui.focus', () => ({}))
  on('ui.scroll', () => ({}))
  on('fs.exists', (_: any, e: any) => ({
    value: [...files.keys()].some(p => p === e.path || p.startsWith(`${e.path}/`)),
  }))
  on('fs.list', (_: any, e: any) => ({
    value: [...files.keys()]
      .filter(p => p.startsWith(`${e.path}/`))
      .map(p => ({
        name: p.slice(e.path.length + 1),
        kind: 'file',
        size: 1,
        mtimeMs: 1,
        isLink: false,
      })),
  }))
  on('fs.stat', (_: any, e: any) => {
    const file = files.get(e.path)
    if (!file) throw new Error('ENOENT')
    return {
      value: { kind: 'file', size: 1, mtimeMs: 1, isLink: false, version: file.version },
    }
  })
  on('fs.read', (_: any, e: any) => {
    const file = files.get(e.path)
    if (!file) throw new Error('ENOENT')
    return { value: file.text }
  })
  on('fs.write', (_: any, e: any) => {
    hooks.beforeWrite()
    const now = files.get(e.path)?.version ?? 0
    if (e.ifVersion !== undefined && e.ifVersion !== now) {
      return { value: { isSet: false, version: now } }
    }
    files.set(e.path, { text: e.text, version: now + 1 })
    return { value: { isSet: true, version: now + 1 } }
  })
  await $.session.start({ cwd: '/work/Apps/Shop', surface: 'terminal', isInteractive: true })
  const run = (input: object) => $.tool.run({ tool: 'mcp__checklist__checklist', ...input })
  const json = () => JSON.parse(files.get(FILE)!.text)
  const create = () =>
    run({
      action: 'create',
      name: 'Add export',
      items: [{ label: 'Read code', detail: 'Start in **src**.' }, { label: 'Write tests' }],
    })
  return { files, hooks, clock, run, json, create }
}

test('create, tick, add and close write the file', async ($, on) => {
  const { run, json, create } = await start($, on)
  expect((await create()).result).toContain('0 of 2 done')
  expect((await create()).deny).toContain('exists')
  expect((await run({ action: 'close', verified: 'x', deferred: 'nothing' })).deny).toContain('1, 2')
  await run({ action: 'tick', item: 1, note: 'one' })
  await run({ action: 'tick', item: 1, note: 'two' })
  expect(json().items[0]).toMatchObject({ done: true, notes: 'one\n\ntwo' })
  await run({ action: 'add', label: 'Ship' })
  await run({ action: 'tick', item: 2 })
  await run({ action: 'tick', item: 3 })
  await run({ action: 'close', verified: 'tests pass', deferred: 'nothing' })
  expect(json().closeout.verified).toBe('tests pass')
  expect((await run({ action: 'tick', item: 9 })).deny).toContain('1 to 3')
})

test('a tick keeps unknown fields', async ($, on) => {
  const { files, run, json, create } = await start($, on)
  await create()
  const data = { ...json(), extra: 1 }
  data.items[0].owner = 'me'
  files.set(FILE, { text: JSON.stringify(data), version: 7 })
  await run({ action: 'tick', item: 1 })
  expect(json()).toMatchObject({ extra: 1 })
  expect(json().items[0]).toMatchObject({ owner: 'me', done: true })
})

test('a file that is not valid is not overwritten, and the pane keeps the last good list', async ($, on) => {
  const { files, clock, run, create } = await start($, on)
  await create()
  files.set(FILE, { text: '{ "items": [', version: 7 })
  expect((await run({ action: 'tick', item: 1 })).deny).toBeDefined()
  expect(files.get(FILE)!.text).toBe('{ "items": [')
  await clock.advance(2000)
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect(await ui.find({ type: 'Text', text: /Cannot read/ })).toBeDefined()
  expect(await ui.find({ key: 'item-0' })).toBeDefined()
  await ui.unmount()
})

test('a write conflict repeats and keeps both changes', async ($, on) => {
  const { files, hooks, run, json, create } = await start($, on)
  await create()
  hooks.beforeWrite = () => {
    hooks.beforeWrite = () => {}
    const data = json()
    data.items[1].done = true
    files.set(FILE, { text: JSON.stringify(data), version: 50 })
  }
  await run({ action: 'tick', item: 1 })
  expect(json().items.map((item: any) => item.done)).toEqual([true, true])
})

test('a tick sets the date, an untick removes it, and the pane shows both dates', async ($, on) => {
  const { files, run, json, create } = await start($, on)
  await create()
  expect(json().createdAt).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/)
  await run({ action: 'tick', item: 1 })
  expect(json().items[0].doneAt).toMatch(/Z$/)
  await run({ action: 'tick', item: 1, done: false })
  expect(json().items[0].doneAt).toBeUndefined()
  const data = json()
  data.createdAt = '2025-03-01T12:00:00Z'
  data.items[0] = { label: 'a', done: true, doneAt: '2025-03-04T12:00:00Z' }
  data.items[1] = { label: 'b', done: true, doneAt: 'not a date' }
  files.set(FILE, { text: JSON.stringify(data), version: 9 })
  await run({ action: 'tick', item: 1, note: 'again' })
  expect(json().items[0].doneAt).toBe('2025-03-04T12:00:00Z')
  expect((await run({ action: 'read' })).result).toContain('Created 1 Mar 2025  Finished 4 Mar 2025')
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect(await ui.find({ type: 'Text', text: /Finished 4 Mar 2025/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /^Mar 2025$/ })).toBeDefined()
  await ui.unmount()
})

test('the newest finished list is first', async ($, on) => {
  const { files, run } = await start($, on)
  const list = (done: boolean, doneAt?: string) =>
    ({ text: JSON.stringify({ items: [{ label: 'a', done, doneAt }] }), version: 1 })
  files.set(`${DIR}/undated.json`, list(true))
  files.set(`${DIR}/old.json`, list(true, '2025-03-04T12:00:00Z'))
  files.set(`${DIR}/new.json`, list(true, '2025-06-07T12:00:00Z'))
  files.set(`${DIR}/open.json`, list(false))
  const { result } = await run({ action: 'read' })
  expect(result.split('\n').map((line: string) => line.split(':')[0])).toEqual(['open', 'new', 'old', 'undated'])
})

test('names and ids stay in the project folder', async ($, on) => {
  const { files, run } = await start($, on)
  await run({ action: 'create', name: '../../Etc/Passwd', items: [{ label: 'a' }] })
  expect([...files.keys()]).toEqual([`${DIR}/etc-passwd.json`])
  expect((await run({ action: 'read', id: '../x' })).deny).toContain('not valid')
  expect((await run({ action: 'create', name: '../', items: [{ label: 'a' }] })).deny).toBeDefined()
})

test('the pane ticks an item and shows its detail on every surface', async ($, on) => {
  const { json, create } = await start($, on)
  await create()
  for (const surface of ['terminal', 'desktop', 'vscode', 'mobile'] as const) {
    const before = json().items[0].done
    const ui = await $.ui.mount({ ...PANE, surface })
    await ui.press({ key: 'tick-0' })
    expect(json().items[0].done).toBe(!before)
    await ui.press({ key: 'item-0' })
    expect(await ui.find({ type: 'Markdown' })).toBeDefined()
    await ui.press({ key: 'item-0' })
    expect(await ui.find({ type: 'Markdown' })).toBeUndefined()
    await ui.unmount()
  }
})

test('the lists view opens a list, and a change from outside shows', async ($, on) => {
  const { files, clock, json, create } = await start($, on)
  await create()
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'lists' })
  await ui.press({ key: 'list-add-export' })
  expect((await ui.find({ key: 'tick-0' }))?.text).toBe('[ ]')
  const data = json()
  data.items[0].done = true
  files.set(FILE, { text: JSON.stringify(data), version: 9 })
  await clock.advance(2000)
  expect((await ui.find({ key: 'tick-0' }))?.text).toBe('[x]')
  await ui.unmount()
})

test('the keys move, tick, show details and open lists', async () => {
  const state = new Map<string, { value: unknown; version: number }>()
  const file = {
    text: JSON.stringify({
      name: 'Add export',
      items: [
        { label: 'a', done: false },
        { label: 'b', done: false },
      ],
    }),
    version: 1,
  }
  const focused: string[] = []
  const engine: any = {
    env: { get: async () => '/home/u' },
    session: { root: async () => '/work/Apps/Shop' },
    state: {
      get: async (ref: any) => state.get(ref.key) ?? { value: undefined, version: 0 },
      set: async (ref: any, value: unknown) => {
        const version = (state.get(ref.key)?.version ?? 0) + 1
        state.set(ref.key, { value, version })
        return { isSet: true, version }
      },
    },
    fs: {
      exists: async () => true,
      list: async () => [{ name: 'add-export.json', kind: 'file', mtimeMs: 1 }],
      stat: async () => ({ version: file.version }),
      read: async () => file.text,
      write: async (_: string, data: string) => {
        file.text = data
        file.version += 1
        return { isSet: true, version: file.version }
      },
    },
    ui: {
      focus: async (e: any) => (focused.push(e.key), {}),
      scroll: async () => ({}),
      toast: () => {},
    },
  }
  const ticks = () => JSON.parse(file.text).items.map((item: any) => item.done)
  await pressKey(engine, 'l', false)
  await pressKey(engine, 'return', false)
  await pressKey(engine, 'j', false)
  await pressKey(engine, 'down', false)
  await pressKey(engine, 'space', false)
  expect(ticks()).toEqual([false, true])
  await pressKey(engine, 'tab', true)
  await pressKey(engine, 'space', false)
  expect(ticks()).toEqual([true, true])
  expect(focused).toEqual(['item-1', 'item-1', 'item-0'])
  await pressKey(engine, 'return', false)
  expect(JSON.stringify(state.get('expanded')!.value)).toContain('0')
})

test('the folder option changes where lists are saved', { options: { folder: '~/lists/' } }, async ($, on) => {
  const { files, create } = await start($, on)
  await create()
  expect([...files.keys()]).toEqual(['/home/u/lists/Apps-Shop/add-export.json'])
})
