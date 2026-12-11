import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer, h, nextTick, reactive, ssrContextKey, type Component, type ComponentPublicInstance, type FunctionalComponent } from 'vue'
import * as Vue from 'vue'
import { compileScript, compileTemplate, parse } from 'vue/compiler-sfc'
import ts from 'typescript'
import { createPinia, setActivePinia } from 'pinia'
import axios, { AxiosError } from 'axios'
import AcceptancePage from './AcceptancePage.vue'
import pageSource from './AcceptancePage.vue?raw'
import GardenReviewSelection from './Acceptance/GardenReviewSelection.vue'
import gardenSource from './Acceptance/GardenReviewSelection.vue?raw'
import { useConfigStore } from '@/store/configStore'
import type { AppConfig } from '@/api/config'
import type { ReviewRound } from './Acceptance/review'

vi.mock('@/route/routes', () => ({ default: {} }))
vi.mock('vue-router', () => ({
  useRoute: () => route, useRouter: () => ({})
}))
vi.mock('./PageLayout/PageTemplate.vue', () => ({
  default: (_: unknown, { slots }: { slots: { content: () => unknown } }) => slots.content()
}))

// Vitest's Node transform emits SSR templates. Compile the checked-in client
// templates with the same Vue compiler to exercise the actual event bindings.
function clientRender(source: string, filename: string) {
  const { descriptor } = parse(source, { filename })
  if (!descriptor.template) throw new Error(`No template in ${filename}`)
  const { code, errors } = compileTemplate({
    source: descriptor.template.content, filename, id: filename,
    compilerOptions: { mode: 'function', hoistStatic: false, bindingMetadata: compileScript(descriptor, { id: filename }).bindings }
  })
  expect(errors).toEqual([])
  const { outputText } = ts.transpileModule(code, { compilerOptions: { target: ts.ScriptTarget.ES2023 } })
  // eslint-disable-next-line @typescript-eslint/no-implied-eval -- trusted local SFC compiler output
  const factory = new Function('Vue', outputText) as (vue: typeof Vue) => () => Vue.VNode
  return factory(Vue)
}
const pageRender = clientRender(pageSource, 'AcceptancePage.vue')
Object.assign(GardenReviewSelection, { render: clientRender(gardenSource, 'GardenReviewSelection.vue') })

// Render the actual page and exercise its button/input bindings without a DOM dependency.
interface Node {
  tag: string; text: string; props: Record<string, unknown>; children: Node[]; parent: Node | null
}
const node = (tag: string, text = ''): Node => ({ tag, text, props: {}, children: [], parent: null })
function detach(child: Node) {
  if (child.parent) child.parent.children.splice(child.parent.children.indexOf(child), 1)
  child.parent = null
}
const renderer = createRenderer<Node, Node>({
  createElement: tag => node(tag), createText: text => node('#text', text), createComment: () => node('#comment'),
  setText: (el, text) => { el.text = text }, setElementText: (el, text) => { el.text = text; el.children = [] },
  patchProp: (el, key, _, value) => { el.props[key] = value },
  parentNode: el => el.parent,
  nextSibling: el => el.parent?.children[el.parent.children.indexOf(el) + 1] ?? null,
  insert(child, parent, anchor = null) {
    detach(child)
    parent.children.splice(anchor ? parent.children.indexOf(anchor) : parent.children.length, 0, child)
    child.parent = parent
  },
  remove: detach
})
const surface: FunctionalComponent = (_, { attrs, slots }) => h('section', attrs, [
  slots.title?.(), slots.default?.(), typeof attrs.text === 'string' ? attrs.text : null
])
const buttonStub: FunctionalComponent = (_, { attrs, slots }) => h('button', attrs, slots.default?.())
const inputStub: FunctionalComponent = (_, { attrs }) => h('input', attrs)
const dialogStub: FunctionalComponent = (_, { attrs, slots }) => h('section', [
  slots.activator?.({ props: { onClick: () => { (attrs['onUpdate:modelValue'] as (value: boolean) => void)(true) } } }),
  attrs.modelValue === true ? h('dialog', slots.default?.()) : null
])
const descendants = (root: Node): Node[] => [root, ...root.children.flatMap(descendants)]
const text = (root: Node): string => root.text + root.children.map(text).join('')
const button = (root: Node, label: string) => descendants(root).find(el => el.tag === 'button' && text(el).trim() === label)
const field = (root: Node, label: string) => descendants(root).find(el => el.tag === 'input' && String(el.props.label).startsWith(label))
function click(root: Node, label: string) {
  const control = button(root, label)
  if (!control) throw new Error(`Missing button: ${label}`)
  expect(control.props.disabled, label).not.toBe(true)
  return (control.props.onClick as (event: Event) => Promise<void> | void)(new Event('click'))
}
async function input(root: Node, label: string, value: string | boolean) {
  const control = field(root, label)
  if (!control) throw new Error(`Missing field: ${label}`)
  expect(control.props.disabled, label).not.toBe(true)
  ;(control.props['onUpdate:modelValue'] as (value: string | boolean) => void)(value)
  await nextTick()
}
interface State {
  teaching: string; heldOut: string; plant: string; separated: boolean
  start: (newRound?: boolean) => Promise<void>; error: string
  round: ReviewRound | null; index: number; feedback: string; after: boolean
  paused: boolean; reviewedThisSitting: number
}
const route = reactive({ query: { kind: 'garden' } })
const origin = 'https://gallery.invalid'
const id = (n: number) => n.toString(16).padStart(64, '0')
const links = (first: number, length: number) => Array.from({ length }, (_, n) => id(first + n)).join(' ')
const get = vi.fn<typeof axios.get>()
const post = vi.fn<typeof axios.post>()
const put = vi.fn<typeof axios.put>()

beforeEach(() => {
  setActivePinia(createPinia())
  route.query.kind = 'garden'
  useConfigStore('mainId').config = { isAdmin: true, readOnlyMode: false } as AppConfig
  vi.stubGlobal('location', new URL(origin))
  get.mockReset().mockResolvedValue({ data: null })
  vi.spyOn(axios, 'get').mockImplementation(get)
  post.mockReset().mockRejectedValue(new Error('private fixture detail'))
  vi.spyOn(axios, 'post').mockImplementation(post)
  put.mockReset().mockRejectedValue(new Error('Unexpected write'))
  vi.spyOn(axios, 'put').mockImplementation(put)
})
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

async function mount() {
  let state: State | undefined
  const subject: Component = { ...AcceptancePage, render: pageRender, created(this: ComponentPublicInstance) {
    state = (this.$ as unknown as { setupState: State }).setupState
  } }
  const app = renderer.createApp(subject)
  for (const component of ['VCard', 'VCardItem', 'VCardTitle', 'VCardSubtitle', 'VCardText', 'VCardActions',
    'VSheet', 'VAlert', 'VProgressLinear', 'VRow', 'VCol', 'VImg', 'VList', 'VListItem', 'VListItemTitle', 'VBtnToggle', 'VSpacer']) {
    app.component(component, surface)
  }
  app.component('VBtn', buttonStub)
  app.component('VDialog', dialogStub)
  app.component('VTextField', inputStub)
  app.component('VCheckbox', inputStub)
  app.provide(ssrContextKey, { modules: new Set<string>() })
  const root = node('root')
  app.mount(root)
  await Promise.resolve()
  await nextTick()
  if (state === undefined) throw new Error('Acceptance page did not mount')
  state.teaching = links(1, 5)
  state.heldOut = links(6, 5)
  state.plant = 'rhubarb'
  state.separated = true
  await nextTick()
  return { app, state, root }
}

function fixtureRound(kind: ReviewRound['kind'], fresh = false): ReviewRound {
  const garden = kind === 'garden'
  return {
    id: `${kind}-${fresh ? 'new' : 'saved'}`, kind, capturedAt: fresh ? 2 : 1,
    model: fresh ? 'new fixture model' : 'saved fixture model', vocabulary: 'fixture',
    materializedAt: 1, libraryRevision: 1, population: 100, plant: garden ? 'fixture plant' : '',
    separationConfirmed: garden, afterCapturedAt: garden && !fresh ? 2 : null,
    photos: Array.from({ length: garden ? 10 : 100 }, (_, n) => ({
      hash: id(n + (fresh ? 101 : 1)), version: 1, timestamp: 1, role: garden ? n < 5 ? 'teaching' : 'heldOut' : 'random',
      enabled: true, pending: false, before: [], after: garden && !fresh && n >= 5 ? [] : null,
      seenBefore: !fresh && (garden || n === 0), seenAfter: false
    })),
    feedback: fresh ? '' : 'Saved fixture UX feedback', effortSeconds: fresh ? 0 : 123
  }
}

function savedReviews() {
  const rounds = { random: fixtureRound('random'), garden: fixtureRound('garden') }
  get.mockImplementation((url, options) => {
    if (url === '/get/acceptance-review') {
      const { kind } = options?.params as { kind: ReviewRound['kind'] }
      return Promise.resolve({ data: rounds[kind] })
    }
    if (url.startsWith('/get/resource/')) return Promise.resolve({ data: { data: { token: 'fixture-token' } } })
    return Promise.reject(new Error('Unexpected fixture request'))
  })
  return rounds
}

async function fillGarden(root: Node) {
  await input(root, 'Plant you can identify', 'fixture plant')
  await input(root, '5–10 teaching photo links', links(101, 5))
  await input(root, '5–10 held-out photo links', links(106, 5))
  await input(root, 'I checked plant identity', true)
}

describe('garden start', () => {
  it.each([
    ['teaching', `${links(1, 5)} https://other.invalid/view/${id(20)}`, 'unrecognized'],
    ['teaching', links(1, 4), '4 distinct'],
    ['heldOut', links(6, 11), '11 distinct'],
    ['teaching', `${links(1, 5)} ${origin}/all/view/${id(1)}?sort=random`, 'duplicate'],
    ['heldOut', links(5, 5), 'both splits']
  ] as const)('does not submit invalid %s input', async (field, value, expected) => {
    const { app, state } = await mount()
    try {
      state[field] = value
      await state.start()
      expect(post).not.toHaveBeenCalled()
      expect(state.error).toContain(expected)
      expect(state.error).not.toContain(id(1))
      expect(state.error).not.toContain('other.invalid')
    } finally { app.unmount() }
  })

  it('sends only recognized photo IDs and keeps server errors private', async () => {
    const { app, state } = await mount()
    try {
      state.teaching = `${links(1, 4)} ${origin}/albums/view/${id(100)}/read/view/${id(5)}?sort=random`
      await state.start()
      expect(post).toHaveBeenCalledWith('/post/acceptance-review', {
        kind: 'garden', teaching: [1, 2, 3, 4, 5].map(id), heldOut: [6, 7, 8, 9, 10].map(id),
        plant: 'rhubarb', separationConfirmed: true
      }, expect.objectContaining({ headers: { 'x-silent-route-resource-error': 'true' } }))
      expect(state.error).toContain('Resume saved review')
      expect(state.error).not.toContain('private fixture detail')
    } finally { app.unmount() }
  })

  it.each([
    [Object.assign(new AxiosError('private fixture detail'), {
      response: { status: 503, data: { kind: 'Unavailable', message: 'Review inputs are not ready' } }
    }), 'indexing and learning'],
    [Object.assign(new AxiosError('private fixture detail'), {
      response: { status: 409, data: { kind: 'Conflict', message: 'Held-out target already taught' } }
    }), 'already has feedback'],
    [new AxiosError('private fixture detail', 'ERR_NETWORK'), 'connection'],
    [new AxiosError('private fixture detail', 'ECONNABORTED'), 'connection'],
    [Object.assign(new AxiosError('private fixture detail'), {
      response: { status: 503, data: { message: 'private fixture detail' } }
    }), 'Resume saved review']
  ] as const)('distinguishes safe start failures without displaying raw errors', async (failure, expected) => {
    const { app, state } = await mount()
    try {
      post.mockRejectedValueOnce(failure)
      await state.start()
      expect(state.error).toContain(expected)
      expect(state.error).not.toContain('private fixture detail')
    } finally { app.unmount() }
  })
})

describe('start new round', () => {
  it.each(['random', 'garden'] as const)('resumes and cancels without replacing the saved %s round', async kind => {
    route.query.kind = kind
    const saved = savedReviews()[kind]
    const { app, state, root } = await mount()
    try {
      expect(text(root)).toContain('saved fixture model')
      await click(root, 'Resume saved review')
      await nextTick()
      expect(get).toHaveBeenCalledWith('/get/acceptance-review', expect.objectContaining({ params: { kind } }))
      if (kind === 'garden') await click(root, 'Review after learning')
      await nextTick()
      await click(root, 'Next')
      await input(root, 'UX feedback', 'Unsaved fixture note')
      const previousIndex = state.index
      await click(root, 'Start new round')
      await nextTick()
      expect(text(root)).toContain(`The saved ${kind} round`)
      expect(text(root)).toContain('The other kind of round')
      expect(text(root)).toContain('tag confirmations and rejections, and learning will not change')
      expect(post).not.toHaveBeenCalled()
      if (kind === 'garden') {
        expect(field(root, 'Plant you can identify')?.props.modelValue).toBe('')
        expect(button(root, 'Replace saved garden round')?.props.disabled).toBe(true)
        await fillGarden(root)
      }
      await click(root, 'Cancel')
      await nextTick()
      expect(button(root, `Replace saved ${kind} round`)).toBeUndefined()
      await state.start(true)
      expect(state.round).toEqual(saved)
      expect(state.index).toBe(previousIndex)
      expect(state.after).toBe(kind === 'garden')
      expect(field(root, 'UX feedback')?.props.modelValue).toBe('Unsaved fixture note')
      expect(post).not.toHaveBeenCalled()
      expect(put).not.toHaveBeenCalled()
    } finally { app.unmount() }
  })

  it.each(['random', 'garden'] as const)('replaces only the confirmed %s round and resets review progress on success', async kind => {
    route.query.kind = kind
    const saved = savedReviews()[kind]
    const fresh = fixtureRound(kind, true)
    post.mockResolvedValueOnce({ data: fresh })
    const { app, state, root } = await mount()
    try {
      if (kind === 'garden') await click(root, 'Review after learning')
      state.paused = true
      state.reviewedThisSitting = 10
      await nextTick()
      await click(root, 'Start new round')
      await nextTick()
      if (kind === 'garden') {
        // Even acknowledging separation cannot bypass the existing selection checks.
        await input(root, 'I checked plant identity', true)
        await click(root, 'Replace saved garden round')
        await nextTick()
        expect(text(root)).toContain('0 distinct photos recognized')
        expect(state.round).toEqual(saved)
        expect(post).not.toHaveBeenCalled()
        await fillGarden(root)
      }
      await click(root, `Replace saved ${kind} round`)
      await nextTick()
      expect(post).toHaveBeenCalledExactlyOnceWith('/post/acceptance-review', {
        kind, newRound: true, teaching: kind === 'garden' ? [101, 102, 103, 104, 105].map(id) : [],
        heldOut: kind === 'garden' ? [106, 107, 108, 109, 110].map(id) : [],
        plant: kind === 'garden' ? 'fixture plant' : '', separationConfirmed: kind === 'garden'
      }, expect.objectContaining({ headers: { 'x-silent-route-resource-error': 'true' } }))
      expect(put).not.toHaveBeenCalled()
      expect(state.round).toEqual(fresh)
      expect(state.index).toBe(0)
      expect(state.after).toBe(false)
      expect(state.paused).toBe(false)
      expect(state.reviewedThisSitting).toBe(0)
      expect(text(root)).toContain('new fixture model')
      expect(field(root, 'UX feedback')?.props.modelValue).toBe('')
      expect(button(root, `Replace saved ${kind} round`)).toBeUndefined()
    } finally { app.unmount() }
  })

  it.each(['random', 'garden'] as const)('leaves the %s review and feedback intact during a replacement and after a failed start', async kind => {
    route.query.kind = kind
    const saved = savedReviews()[kind]
    const { app, state, root } = await mount()
    try {
      if (kind === 'garden') await click(root, 'Review after learning')
      await nextTick()
      await input(root, 'UX feedback', 'Fixture draft')
      await click(root, 'Start new round')
      await nextTick()
      if (kind === 'garden') await fillGarden(root)
      let fail!: (reason: Error) => void
      post.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject }))
      const pending = click(root, `Replace saved ${kind} round`)
      await nextTick()
      expect(button(root, 'Cancel')?.props.disabled).toBe(true)
      expect(button(root, `Replace saved ${kind} round`)?.props.disabled).toBe(true)
      expect(state.round).toEqual(saved)
      fail(new AxiosError('private fixture detail', 'ECONNABORTED'))
      await pending
      await nextTick()
      expect(text(root)).toContain('Resume saved review before retrying')
      expect(text(root)).not.toContain('private fixture detail')
      expect(state.round).toEqual(saved)
      expect(state.after).toBe(kind === 'garden')
      expect(state.feedback).toBe('Fixture draft')
      expect(button(root, `Replace saved ${kind} round`)).toBeUndefined()
      expect(post).toHaveBeenCalledTimes(1)
      expect(put).not.toHaveBeenCalled()
    } finally { app.unmount() }
  })

  it('does not carry a replacement confirmation or late response to the other kind', async () => {
    route.query.kind = 'random'
    const rounds = savedReviews()
    const { app, state, root } = await mount()
    try {
      await click(root, 'Start new round')
      await nextTick()
      route.query.kind = 'garden'
      await state.start(true)
      await Promise.resolve()
      await nextTick()
      await nextTick()
      expect(button(root, 'Replace saved garden round')).toBeUndefined()
      expect(post).not.toHaveBeenCalled()

      await click(root, 'Start new round')
      await nextTick()
      await fillGarden(root)
      let finish!: (response: { data: ReviewRound }) => void
      post.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
      const pending = click(root, 'Replace saved garden round')
      route.query.kind = 'random'
      await Promise.resolve()
      await nextTick()
      await nextTick()
      finish({ data: fixtureRound('garden', true) })
      await pending
      await nextTick()
      expect(state.round).toEqual(rounds.random)
      expect(post).toHaveBeenCalledExactlyOnceWith('/post/acceptance-review', expect.objectContaining({ kind: 'garden', newRound: true }), expect.anything())
      expect(button(root, 'Replace saved random round')).toBeUndefined()
    } finally { app.unmount() }
  })

  it.each([
    { isAdmin: false, readOnlyMode: false },
    { isAdmin: true, readOnlyMode: true }
  ])('does not offer replacement without write permission (%j)', async permissions => {
    useConfigStore('mainId').config = permissions as AppConfig
    savedReviews()
    const { app, state, root } = await mount()
    try {
      expect(button(root, 'Start new round')).toBeUndefined()
      await state.start(true)
      expect(post).not.toHaveBeenCalled()
      if (permissions.isAdmin) expect(button(root, 'Resume saved review')).toBeDefined()
    } finally { app.unmount() }
  })

  it.each(['random', 'garden'] as const)('freezes the initial %s sample without requesting replacement', async kind => {
    route.query.kind = kind
    const { app, root } = await mount()
    try {
      expect(button(root, 'Start new round')).toBeUndefined()
      if (kind === 'garden') await fillGarden(root)
      await click(root, kind === 'garden' ? 'Freeze garden baseline' : 'Freeze random sample')
      expect(post).toHaveBeenCalledExactlyOnceWith('/post/acceptance-review', {
        kind, teaching: kind === 'garden' ? [101, 102, 103, 104, 105].map(id) : [],
        heldOut: kind === 'garden' ? [106, 107, 108, 109, 110].map(id) : [],
        plant: kind === 'garden' ? 'fixture plant' : '', separationConfirmed: kind === 'garden'
      }, expect.anything())
    } finally { app.unmount() }
  })
})
