import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

import type { Checklist, Item, Summary, View } from '../types'

const PANE = 'checklist'
const TOOL = 'mcp__checklist__checklist'
const POLL_MS = 2000
const WRITE_TRIES = 5

let baseFolder = '~/.local/share/claude-checklists'

const EMPTY: View = { path: null, list: null, version: 0, error: null, lists: [] }
const view = atom({ plugin: 'checklist', key: 'view' } as const, EMPTY, { shape: 'view-1' })
const expanded = atom({ plugin: 'checklist', key: 'expanded' } as const, null, {
  shape: 'expanded-1',
})
const selected = atom({ plugin: 'checklist', key: 'selected' } as const, 0, {
  shape: 'selected-1',
})

const KEYS = ['j', 'k', 'l', 'up', 'down', 'tab', 'space', 'return'] as const

const DESCRIPTION = `Live checklist that the user sees in a pane beside the chat. The user can tick items too.
Use it to track a task with several steps. Do not write the checklist files by hand.
Actions:
- create: name, items (label, optional Markdown detail), optional spec (path of the spec or plan) and doneMeans (what "done" means). Put the items in execution order.
- read: with id, opens that list. With no id, returns the active list, or the lists of this project when none is active.
- tick: item (number from 1), done (default true), optional note (what was done, Markdown). Tick an item only when its work is complete, and tick it immediately.
- add: label, optional detail. Adds an item at the end.
- close: verified (the checks that ran and their results), deferred (what was left out and why, or "nothing"). Use it when all items are done.
Each result shows the list as it is now, with the ticks of the user.`

const SCHEMA = {
  type: 'object',
  properties: {
    action: { type: 'string', enum: ['create', 'read', 'tick', 'add', 'close'] },
    id: { type: 'string', description: 'read: the id of a list' },
    name: { type: 'string' },
    spec: { type: 'string' },
    doneMeans: { type: 'string' },
    items: {
      type: 'array',
      items: {
        type: 'object',
        properties: { label: { type: 'string' }, detail: { type: 'string' } },
        required: ['label'],
      },
    },
    item: { type: 'integer', minimum: 1 },
    done: { type: 'boolean' },
    note: { type: 'string' },
    label: { type: 'string' },
    detail: { type: 'string' },
    verified: { type: 'string' },
    deferred: { type: 'string' },
  },
  required: ['action'],
}

const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error))
const idOf = (path: string) => path.slice(path.lastIndexOf('/') + 1, -'.json'.length)
const doneCount = (list: Checklist) => list.items.filter(item => item.done).length
const isFinished = (one: Summary) => one.total > 0 && one.done === one.total
const now = () => new Date().toISOString().replace(/\.\d+Z$/, 'Z')
const timeOf = (value: unknown) => (typeof value === 'string' ? Date.parse(value) || 0 : 0)
const lastTick = (list: Checklist) =>
  Math.max(0, ...list.items.map(item => (item.done ? timeOf(item.doneAt) : 0)))

const MONTHS = 'Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec'.split(' ')

function day(time: number): string {
  const date = new Date(time)
  return `${date.getDate()} ${MONTHS[date.getMonth()]} ${date.getFullYear()}`
}

function shortDay(time: number): string {
  const date = new Date(time)
  const month = MONTHS[date.getMonth()]
  const isThisYear = date.getFullYear() === new Date().getFullYear()
  return isThisYear ? `${date.getDate()} ${month}` : `${month} ${date.getFullYear()}`
}

function dayAndTime(time: number): string {
  const date = new Date(time)
  const two = (value: number) => String(value).padStart(2, '0')
  return `${day(time)}, ${two(date.getHours())}:${two(date.getMinutes())}`
}

function age(time: number): string {
  const midnight = (value: number) => new Date(value).setHours(0, 0, 0, 0)
  const days = Math.round((midnight(Date.now()) - midnight(time)) / 86_400_000)
  if (days <= 0) return 'made today'
  return days === 1 ? '1 day old' : `${days} days old`
}

function dates(list: Checklist): string {
  const created = timeOf(list.createdAt)
  const last = lastTick(list)
  const made = created ? `Created ${day(created)}` : 'No creation date'
  if (list.items.length > 0 && list.items.every(item => item.done)) {
    return `${made}  ${last ? `Finished ${day(last)}` : 'No finish date'}`
  }
  return `${made}${created ? `, ${age(created)}` : ''}${last ? `  Last tick ${day(last)}` : ''}`
}

function setDone(item: Item, isDone: boolean): void {
  if (item.done === isDone) return
  item.done = isDone
  if (isDone) item.doneAt = now()
  else delete item.doneAt
}

const clean = (text: string) => text.replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, ' ')
const oneLine = (text: string) => clean(text).replace(/\s+/g, ' ').trim()

function slug(name: string): string {
  const id = name
    .normalize('NFKD')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 60)
    .replace(/^-+|-+$/g, '')
  if (!id) throw new Error('The name must contain a letter or a digit.')
  return id
}

function text(value: unknown, field: string): string {
  if (typeof value !== 'string' || !value.trim()) throw new Error(`"${field}" must be a text.`)
  return value
}

function optionalText(value: unknown, field: string): string | undefined {
  return value === undefined || value === '' ? undefined : text(value, field)
}

function parse(source: string): Checklist {
  const data = JSON.parse(source)
  const isText = (value: unknown) => value === undefined || typeof value === 'string'
  const isObject = (value: unknown) =>
    typeof value === 'object' && value !== null && !Array.isArray(value)
  const isValid =
    isObject(data) &&
    isText(data.name) &&
    isText(data.spec) &&
    Array.isArray(data.items) &&
    data.items.every(
      (item: any) =>
        isObject(item) &&
        typeof item.label === 'string' &&
        typeof item.done === 'boolean' &&
        isText(item.detail) &&
        isText(item.notes),
    ) &&
    (data.closeout === undefined ||
      (isObject(data.closeout) &&
        isText(data.closeout.doneMeans) &&
        isText(data.closeout.verified) &&
        isText(data.closeout.deferred)))
  if (!isValid) throw new Error('The file does not have the checklist format.')
  return data
}

async function folder($: EngineInterface): Promise<string> {
  const home = await $.env.get('HOME')
  if (!home) throw new Error('HOME is not set.')
  const root = await $.session.root()
  const project = root
    .split('/')
    .filter(Boolean)
    .slice(-2)
    .join('-')
    .replace(/[^A-Za-z0-9._-]/g, '-')
  const base = baseFolder.replace(/^~(?=\/)/, home).replace(/\/+$/, '')
  if (!base.startsWith('/')) throw new Error('The checklist folder must be a full path.')
  return `${base}/${project || 'root'}`
}

async function summaries($: EngineInterface): Promise<Summary[]> {
  const dir = await folder($)
  if (!(await $.fs.exists(dir))) return []
  const files = (await $.fs.list(dir)).filter(f => f.kind === 'file' && f.name.endsWith('.json'))
  files.sort((a, b) => b.mtimeMs - a.mtimeMs)
  const lists = await Promise.all(
    files.map(async file => {
      const id = idOf(file.name)
      try {
        const list = parse(await $.fs.read(`${dir}/${file.name}`))
        const name = oneLine(list.name ?? '') || id
        return {
          id,
          name,
          done: doneCount(list),
          total: list.items.length,
          isValid: true,
          lastTick: lastTick(list),
        }
      } catch {
        return { id, name: id, done: 0, total: 0, isValid: false }
      }
    }),
  )
  const finished = lists.filter(isFinished)
  finished.sort((a, b) => (b.lastTick ?? 0) - (a.lastTick ?? 0))
  return [...lists.filter(one => !isFinished(one)), ...finished]
}

async function showLists($: EngineInterface): Promise<Summary[]> {
  const lists = await summaries($)
  await update($, view, () => ({ ...EMPTY, lists }))
  await update($, expanded, () => null)
  await update($, selected, () => 0)
  return lists
}

async function show($: EngineInterface, path: string): Promise<void> {
  let version = 0
  let list: Checklist | null = null
  let error: string | null = null
  try {
    version = (await $.fs.stat(path)).version ?? 0
    list = parse(await $.fs.read(path))
  } catch (cause) {
    error = messageOf(cause)
  }
  const before = await read($, view)
  if (before.path === path && before.version === version && before.error === error) return
  if (before.path !== path) {
    await update($, expanded, () => null)
    await update($, selected, () => Math.max(0, list?.items.findIndex(item => !item.done) ?? 0))
  }
  await update($, view, old => ({
    ...old,
    path,
    version,
    error,
    list: list ?? (old.path === path ? old.list : null),
  }))
}

async function change(
  $: EngineInterface,
  path: string,
  edit: (list: Checklist) => void,
): Promise<Checklist> {
  for (let attempt = 0; attempt < WRITE_TRIES; attempt++) {
    const { version } = await $.fs.stat(path)
    if (version === undefined) throw new Error('The file has no version, so a safe write is not possible.')
    const list = parse(await $.fs.read(path))
    edit(list)
    const written = await $.fs.write(path, JSON.stringify(list, null, 2) + '\n', {
      ifVersion: version,
    })
    if (written.isSet) {
      await show($, path)
      return list
    }
  }
  throw new Error('A different program changes the file continuously. Try again.')
}

function describe(path: string, list: Checklist, isFull = false): string {
  const lines = [
    `${list.name ?? idOf(path)} (id: ${idOf(path)}): ${doneCount(list)} of ${list.items.length} done`,
  ]
  if (list.spec) lines.push(`Spec: ${list.spec}`)
  if (isFull) lines.push(dates(list))
  list.items.forEach((item, index) => {
    lines.push(`[${item.done ? 'x' : ' '}] ${index + 1}. ${item.label}`)
    if (isFull && item.done && timeOf(item.doneAt)) lines.push(`Done: ${dayAndTime(timeOf(item.doneAt))}`)
    if (isFull && item.detail) lines.push(`Detail: ${item.detail}`)
    if (isFull && item.notes) lines.push(`Notes: ${item.notes}`)
  })
  if (isFull && list.closeout) lines.push(`Close-out: ${JSON.stringify(list.closeout)}`)
  if (list.items.every(item => item.done) && !list.closeout?.verified) {
    lines.push('All items are done. Use the close action.')
  }
  return lines.join('\n')
}

async function toggle($: EngineInterface, path: string, index: number): Promise<void> {
  try {
    await change($, path, current => {
      const item = current.items[index]
      if (item) setDone(item, !item.done)
    })
  } catch (cause) {
    $.ui.toast(`Checklist not saved: ${messageOf(cause)}`)
  }
}

async function openList($: EngineInterface, id: string): Promise<void> {
  await show($, `${await folder($)}/${id}.json`)
}

async function refresh($: EngineInterface): Promise<void> {
  const { path } = await read($, view)
  if (path) await show($, path)
  else await showLists($)
}

export async function pressKey($: EngineInterface, key: string, isShift: boolean): Promise<void> {
  const { path, list, lists } = await read($, view)
  const count = path ? (list?.items.length ?? 0) : lists.length
  if (key === 'l') {
    await showLists($)
    return
  }
  if (count === 0) return
  const index = Math.min(await read($, selected), count - 1)
  if (key === 'space' || key === 'return') {
    if (!path) await openList($, lists[index]!.id)
    else if (key === 'space') await toggle($, path, index)
    else await update($, expanded, now => (now === index ? null : index))
    return
  }
  const isUp = key === 'k' || key === 'up' || (key === 'tab' && isShift)
  const target = Math.max(0, Math.min(count - 1, index + (isUp ? -1 : 1)))
  const element = path ? `item-${target}` : `list-${lists[target]!.id}`
  await update($, selected, () => target)
  await $.ui.focus({ requestId: PANE, key: element })
  await $.ui.scroll({ in: PANE, to: { key: element } })
}

async function activePath($: EngineInterface): Promise<string> {
  const { path } = await read($, view)
  if (!path) throw new Error('No list is active. Use create, or read with an id.')
  return path
}

async function runTool($: EngineInterface, input: Record<string, unknown>): Promise<string> {
  switch (input.action) {
    case 'create': {
      const name = text(input.name, 'name')
      if (!Array.isArray(input.items) || input.items.length === 0) {
        throw new Error('"items" must contain one item or more.')
      }
      const list: Checklist = {
        name,
        createdAt: now(),
        spec: optionalText(input.spec, 'spec'),
        items: input.items.map(item => ({
          label: text(item?.label, 'label'),
          done: false,
          detail: optionalText(item?.detail, 'detail') ?? '',
          notes: '',
        })),
        closeout: {
          doneMeans: optionalText(input.doneMeans, 'doneMeans') ?? '',
          verified: '',
          deferred: '',
        },
      }
      const path = `${await folder($)}/${slug(name)}.json`
      const written = await $.fs.write(path, JSON.stringify(list, null, 2) + '\n', { ifVersion: 0 })
      if (!written.isSet) {
        throw new Error(`The list "${idOf(path)}" exists. Read it, or use a different name.`)
      }
      await show($, path)
      await $.ui.open({ id: PANE, title: 'Checklist' })
      return describe(path, list)
    }
    case 'read': {
      const active = (await read($, view)).path
      if (input.id === undefined && !active) {
        const lists = await showLists($)
        if (lists.length === 0) return 'This project has no checklists.'
        return lists
          .map(l => (l.isValid ? `${l.id}: ${l.name}, ${l.done} of ${l.total} done` : `${l.id}: not valid`))
          .join('\n')
      }
      let path = active
      if (input.id !== undefined) {
        const id = text(input.id, 'id')
        if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(id)) throw new Error('The id is not valid.')
        path = `${await folder($)}/${id}.json`
        if (!(await $.fs.exists(path))) throw new Error(`No list has the id "${id}".`)
      }
      const list = parse(await $.fs.read(path!))
      await show($, path!)
      return describe(path!, list, true)
    }
    case 'tick': {
      const path = await activePath($)
      const number = input.item
      const isDone = input.done ?? true
      if (typeof isDone !== 'boolean') throw new Error('"done" must be true or false.')
      const note = optionalText(input.note, 'note')
      const list = await change($, path, current => {
        const item = typeof number === 'number' ? current.items[number - 1] : undefined
        if (!item) throw new Error(`"item" must be a number from 1 to ${current.items.length}.`)
        setDone(item, isDone)
        if (note) item.notes = item.notes ? `${item.notes}\n\n${note}` : note
      })
      return describe(path, list)
    }
    case 'add': {
      const path = await activePath($)
      const label = text(input.label, 'label')
      const detail = optionalText(input.detail, 'detail') ?? ''
      const list = await change($, path, current => {
        current.items.push({ label, done: false, detail, notes: '' })
      })
      return describe(path, list)
    }
    case 'close': {
      const path = await activePath($)
      const verified = text(input.verified, 'verified')
      const deferred = text(input.deferred, 'deferred')
      const list = await change($, path, current => {
        const open = current.items.flatMap((item, index) => (item.done ? [] : [index + 1]))
        if (open.length > 0) throw new Error(`These items are open: ${open.join(', ')}.`)
        current.closeout = { ...current.closeout, verified, deferred }
      })
      return describe(path, list)
    }
    default:
      throw new Error('"action" must be create, read, tick, add or close.')
  }
}

export const register: Register = (on, options) => {
  if (typeof options.folder === 'string' && options.folder) baseFolder = options.folder
  let keyQueue: Promise<void> = Promise.resolve()

  on('session.start', async ($, e, next) => {
    await $.command.register({ name: 'checklist', description: 'Show the checklist pane' })
    await $.tool.register({
      name: 'checklist',
      title: 'Checklist',
      description: DESCRIPTION,
      inputSchema: SCHEMA,
      isDeferred: false,
    })
    $.clock.every(POLL_MS, async () => {
      const { path } = await read($, view)
      if (!path) return
      const panes = await $.ui.panes()
      if (panes.some(pane => pane.id === PANE)) await show($, path)
    })

    return next(e)
  })

  on('command.run', { command: 'checklist' }, async $ => {
    await refresh($)
    await $.ui.open({ id: PANE, title: 'Checklist', focus: true })

    return { text: 'Checklist pane opened.' }
  })

  on('ui.key', { component: 'Prompt', key: 'ctrl+x c' }, async $ => {
    void $.ui.open({ id: PANE, title: 'Checklist', focus: true })
    void refresh($)

    return {}
  })

  // An answer after 50 ms lets the key through, so the work runs in a queue.
  on('ui.key', { component: 'Pane', requestId: PANE, key: KEYS }, ($, e, next) => {
    if (e.ctrl || e.meta) return next(e)
    keyQueue = keyQueue
      .then(() => pressKey($, e.key, e.shift === true))
      .catch(cause => $.ui.toast(`Checklist: ${messageOf(cause)}`))

    return {}
  })

  on('ui.focus', { component: 'Pane', requestId: PANE }, async ($, e, next) => {
    const row = /^(?:item|tick)-(\d+)$/.exec(e.element ?? '')
    if (row) await update($, selected, () => Number(row[1]))
    if (e.element?.startsWith('list-')) {
      const { lists } = await read($, view)
      const index = lists.findIndex(one => `list-${one.id}` === e.element)
      if (index >= 0) await update($, selected, () => index)
    }

    return next(e)
  })

  on('tool.run', { tool: TOOL }, async ($, e) => {
    try {
      return { result: await runTool($, e as unknown as Record<string, unknown>) }
    } catch (error) {
      return { deny: messageOf(error) }
    }
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const { Box, Button, Markdown, Text } = $.ui.resolve(e)
    const { path, list, error, lists } = await read($, view)
    const openItem = await read($, expanded)
    const current = await read($, selected)
    const isFocused = e.props.isFocused
    const highlight = (index: number) =>
      isFocused && index === current ? { backgroundColor: 'userMessageBackground' } : {}
    const start = (index: number) => (index === current ? { autoFocus: true as const } : {})
    const hint = (keys: string) =>
      e.surface === 'terminal' && (
        <Box paddingX={1}>
          <Text dimColor wrap="truncate-end">
            {isFocused ? `${keys}  esc chat` : 'ctrl+x c: use the keys'}
          </Text>
        </Box>
      )

    if (!path) {
      return (
        <Box flexDirection="column" padding={1} gap={1}>
          <Box flexDirection="column" paddingX={1} gap={1}>
            <Text bold>Checklists of this project</Text>
            {lists.length === 0 && (
              <Text dimColor>No checklists in this project. Ask Claude to make one.</Text>
            )}
          </Box>
          <Box flexDirection="column" overflowY="scroll">
            {lists.map((one, index) => (
              <Box
                flexDirection="row"
                justifyContent="space-between"
                gap={2}
                paddingX={1}
                {...highlight(index)}
              >
                <Button
                  key={`list-${one.id}`}
                  plain
                  dimColor={isFinished(one)}
                  {...start(index)}
                  onPress={() => openList($, one.id)}
                >
                  {one.name}
                </Button>
                {one.isValid ? (
                  <Text dimColor={isFinished(one)}>
                    {isFinished(one) && one.lastTick ? shortDay(one.lastTick) : `${one.done} of ${one.total}`}
                  </Text>
                ) : (
                  <Text color="error">not valid</Text>
                )}
              </Box>
            ))}
          </Box>
          {hint('j/k move  enter open')}
        </Box>
      )
    }

    const done = list ? doneCount(list) : 0
    const total = list?.items.length ?? 0
    const next = list?.items.findIndex(item => !item.done) ?? -1
    const percent = total > 0 ? Math.round((done / total) * 100) : 0
    const closeout = list?.closeout

    return (
      <Box flexDirection="column" padding={1} gap={1}>
        <Box flexDirection="column" paddingX={1}>
          <Box flexDirection="row" justifyContent="space-between" gap={2}>
            <Text bold>{oneLine(list?.name ?? '') || idOf(path)}</Text>
            <Text color={total > 0 && done === total ? 'success' : 'text'}>{`${done} of ${total}`}</Text>
          </Box>
          <Box height={1} backgroundColor="userMessageBackground">
            {percent > 0 && <Box height={1} width={`${percent}%`} backgroundColor="success" />}
          </Box>
          {list && <Text dimColor>{dates(list)}</Text>}
          {list?.spec && <Text dimColor>{oneLine(list.spec)}</Text>}
          {error && (
            <Text color="error">
              Cannot read {path}: {oneLine(error)}
            </Text>
          )}
        </Box>
        <Box flexDirection="column" overflowY="scroll">
          {list?.items.map((item, index) => (
            <Box flexDirection="column">
              <Box flexDirection="row" gap={1} paddingX={1} {...highlight(index)}>
                <Box flexShrink={0}>
                  <Button key={`tick-${index}`} plain onPress={() => toggle($, path, index)}>
                    <Text color={item.done ? 'success' : 'text'}>{item.done ? '[x]' : '[ ]'}</Text>
                  </Button>
                </Box>
                <Box flexShrink={0}>
                  <Text dimColor>{String(index + 1).padStart(String(total).length)}</Text>
                </Box>
                <Box flexGrow={1}>
                  <Button
                    key={`item-${index}`}
                    plain
                    {...start(index)}
                    onPress={() => update($, expanded, now => (now === index ? null : index))}
                  >
                    <Text dimColor={item.done} strikethrough={item.done} bold={index === next}>
                      {oneLine(item.label) || '(no name)'}
                    </Text>
                  </Button>
                </Box>
                {item.done && timeOf(item.doneAt) > 0 && (
                  <Box flexShrink={0}>
                    <Text dimColor>{shortDay(timeOf(item.doneAt))}</Text>
                  </Box>
                )}
              </Box>
              {openItem === index && (
                <Box flexDirection="row" gap={1} paddingLeft={5} paddingRight={1} marginY={1}>
                  <Box width={1} flexShrink={0} backgroundColor="promptBorder" />
                  <Box flexDirection="column">
                    {item.done && timeOf(item.doneAt) > 0 && (
                      <Text dimColor>Done {dayAndTime(timeOf(item.doneAt))}</Text>
                    )}
                    {item.detail ? (
                      <Markdown text={clean(item.detail).slice(0, 20000)} />
                    ) : (
                      <Text dimColor>No detail.</Text>
                    )}
                    {item.notes && <Text bold>Notes</Text>}
                    {item.notes && <Markdown text={clean(item.notes).slice(0, 20000)} />}
                  </Box>
                </Box>
              )}
            </Box>
          ))}
          {total > 0 && done === total && closeout && (
            <Box flexDirection="column" paddingX={1} marginTop={1}>
              <Text bold color="success">
                Close-out
              </Text>
              <Text>Done means: {oneLine(closeout.doneMeans ?? '') || '-'}</Text>
              <Text>Verified: {oneLine(closeout.verified ?? '') || '-'}</Text>
              <Text>Deferred: {oneLine(closeout.deferred ?? '') || '-'}</Text>
            </Box>
          )}
        </Box>
        <Box paddingX={1}>
          <Button key="lists" plain dimColor onPress={() => showLists($)}>
            All lists
          </Button>
        </Box>
        {hint('j/k move  space tick  enter details  l lists')}
      </Box>
    )
  })
}
