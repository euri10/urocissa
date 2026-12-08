import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer, nextTick, ssrContextKey, type Component, type ComponentPublicInstance } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import axios, { AxiosError } from 'axios'
import AcceptancePage from './AcceptancePage.vue'
import { useConfigStore } from '@/store/configStore'
import type { AppConfig } from '@/api/config'

vi.mock('@/route/routes', () => ({ default: {} }))
vi.mock('vue-router', () => ({
  useRoute: () => ({ query: { kind: 'garden' } }), useRouter: () => ({})
}))
vi.mock('./PageLayout/PageTemplate.vue', () => ({ default: { render: () => null } }))

const renderer = createRenderer<Record<string, unknown>, Record<string, unknown>>({
  createElement: () => ({}), createText: () => ({}), createComment: () => ({}),
  setText: () => undefined, setElementText: () => undefined, patchProp: () => undefined,
  parentNode: () => null, nextSibling: () => null, insert: () => undefined, remove: () => undefined
})
interface State {
  teaching: string; heldOut: string; plant: string; separated: boolean
  start: () => Promise<void>; error: string
}
const origin = 'https://photos.sslc.rocks'
const id = (n: number) => n.toString(16).padStart(64, '0')
const links = (first: number, length: number) => Array.from({ length }, (_, n) => id(first + n)).join(' ')
const post = vi.fn<typeof axios.post>()

beforeEach(() => {
  setActivePinia(createPinia())
  useConfigStore('mainId').config = { isAdmin: true, readOnlyMode: false } as AppConfig
  vi.stubGlobal('location', new URL(origin))
  vi.spyOn(axios, 'get').mockResolvedValue({ data: null })
  post.mockReset().mockRejectedValue(new Error('private fixture detail'))
  vi.spyOn(axios, 'post').mockImplementation(post)
})
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

async function mount() {
  let state: State | undefined
  const subject: Component = { ...AcceptancePage, render: () => null, created(this: ComponentPublicInstance) {
    state = (this.$ as unknown as { setupState: State }).setupState
  } }
  const app = renderer.createApp(subject)
  app.provide(ssrContextKey, { modules: new Set<string>() })
  app.mount({})
  await nextTick()
  if (state === undefined) throw new Error('Acceptance page did not mount')
  state.teaching = links(1, 5)
  state.heldOut = links(6, 5)
  state.plant = 'rhubarb'
  state.separated = true
  return { app, state }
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
