import { createPinia, setActivePinia } from 'pinia'
import { effectScope, markRaw, reactive, type EffectScope } from 'vue'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useConfigStore } from '@/store/configStore'
import { useUploadStore, type UploadQueueItem, type UploadStatus } from '@/store/uploadStore'
import type { AppConfig } from '@/api/config'
import { useUploadWakeLock } from './useUploadWakeLock'

vi.mock('@/route/routes', () => ({ default: { push: vi.fn() } }))

class Sentinel extends EventTarget {
  readonly type = 'screen'
  onrelease = null
  released = false
  release = vi.fn(() => {
    this.revoke()
    return Promise.resolve()
  })

  revoke(): void {
    this.released = true
    this.dispatchEvent(new Event('release'))
  }
}

describe('owner upload screen wake lock', () => {
  let scope: EffectScope
  let page: EventTarget & { visibilityState: DocumentVisibilityState }
  let request: ReturnType<typeof vi.fn<WakeLock['request']>>
  let first: Sentinel

  function visibility(state: DocumentVisibilityState): void {
    page.visibilityState = state
    page.dispatchEvent(new Event('visibilitychange'))
  }

  function addWork(status: UploadStatus = 'pending', shared = false): UploadQueueItem {
    const store = useUploadStore('mainId')
    const item = reactive<UploadQueueItem>({
      id: `item-${store.items.length}`,
      runId: 'run',
      file: markRaw(new File(['photo'], 'photo.jpg')),
      target: shared ? { share: { albumId: 'album', shareId: 'share' } } : {},
      status,
      loaded: 0,
      total: 5
    })
    store.items.push(item)
    return item
  }

  function mount(): void {
    scope.run(useUploadWakeLock)
  }

  beforeEach(() => {
    setActivePinia(createPinia())
    useConfigStore('mainId').config = { isAdmin: true, readOnlyMode: false } as AppConfig
    page = Object.assign(new EventTarget(), { visibilityState: 'visible' as const })
    first = new Sentinel()
    request = vi.fn<WakeLock['request']>().mockResolvedValue(first)
    vi.stubGlobal('document', page)
    vi.stubGlobal('navigator', { wakeLock: { request } })
    scope = effectScope()
  })

  afterEach(() => {
    scope.stop()
    vi.unstubAllGlobals()
  })

  it.each(['success', 'error', 'canceled'] as const)('holds one lock until the last active item is %s', async (terminal) => {
    mount()
    expect(request).not.toHaveBeenCalled()
    const item = addWork()
    const next = addWork()
    await Promise.resolve()
    expect(request).toHaveBeenCalledExactlyOnceWith('screen')

    item.status = 'uploading'
    item.status = 'processing'
    item.status = 'success'
    expect(first.release).not.toHaveBeenCalled()
    next.status = terminal
    expect(first.release).toHaveBeenCalledOnce()
    expect(request).toHaveBeenCalledOnce()

    request.mockResolvedValueOnce(new Sentinel())
    next.status = 'pending'
    expect(request).toHaveBeenCalledTimes(2)
    await Promise.resolve()
  })

  it('never holds a lock for guests or share uploads', async () => {
    const config = useConfigStore('mainId')
    config.config = { isAdmin: false, readOnlyMode: false } as AppConfig
    mount()
    const guest = addWork()
    guest.status = 'success'
    addWork('uploading', true)
    config.config.isAdmin = true
    expect(request).not.toHaveBeenCalled()

    addWork('uploading')
    await Promise.resolve()
    expect(request).toHaveBeenCalledOnce()
    config.config.isAdmin = false
    expect(first.release).toHaveBeenCalledOnce()
  })

  it('requests only while visible and reacquires after returning during work', async () => {
    const second = new Sentinel()
    request.mockResolvedValueOnce(first).mockResolvedValueOnce(second)
    visibility('hidden')
    mount()
    const item = addWork('processing')
    expect(request).not.toHaveBeenCalled()

    visibility('visible')
    await Promise.resolve()
    expect(request).toHaveBeenCalledOnce()
    visibility('hidden')
    expect(first.release).toHaveBeenCalledOnce()
    visibility('visible')
    await Promise.resolve()
    expect(request).toHaveBeenCalledTimes(2)
    visibility('hidden')
    expect(second.release).toHaveBeenCalledOnce()
    item.status = 'success'
    visibility('visible')
    expect(request).toHaveBeenCalledTimes(2)
  })

  it('does nothing when unsupported', () => {
    vi.stubGlobal('navigator', {})
    mount()
    addWork()
    visibility('hidden')
    visibility('visible')
    expect(request).not.toHaveBeenCalled()
  })

  it('does not loop after denial or browser release; retries on visibility return', async () => {
    request.mockRejectedValueOnce(new DOMException('Denied', 'NotAllowedError'))
    mount()
    const item = addWork()
    await Promise.resolve()
    item.status = 'uploading'
    item.status = 'processing'
    expect(request).toHaveBeenCalledOnce()

    visibility('hidden')
    visibility('visible')
    await Promise.resolve()
    expect(request).toHaveBeenCalledTimes(2)
    first.revoke()
    await Promise.resolve()
    expect(request).toHaveBeenCalledTimes(2)

    request.mockResolvedValueOnce(new Sentinel())
    visibility('hidden')
    expect(first.release).not.toHaveBeenCalled()
    visibility('visible')
    await Promise.resolve()
    expect(request).toHaveBeenCalledTimes(3)
  })

  it.each(['idle', 'hidden', 'disposed'] as const)('releases a pending request that resolves after becoming %s', async (reason) => {
    let resolve: ((sentinel: Sentinel) => void) | undefined
    request.mockReturnValueOnce(new Promise<Sentinel>((done) => { resolve = done }))
    mount()
    const item = addWork()
    expect(request).toHaveBeenCalledOnce()

    if (reason === 'idle') item.status = 'canceled'
    if (reason === 'hidden') visibility('hidden')
    if (reason === 'disposed') scope.stop()
    resolve?.(first)
    await Promise.resolve()
    expect(first.release).toHaveBeenCalledOnce()
    expect(request).toHaveBeenCalledOnce()
  })

  it('serializes pending requests and retries a denial if visibility returned meanwhile', async () => {
    let reject: ((error: Error) => void) | undefined
    request.mockReturnValueOnce(new Promise<Sentinel>((_resolve, fail) => { reject = fail }))
    mount()
    addWork()
    visibility('hidden')
    visibility('visible')
    expect(request).toHaveBeenCalledOnce()
    reject?.(new DOMException('Hidden', 'NotAllowedError'))
    await Promise.resolve()
    await Promise.resolve()
    expect(request).toHaveBeenCalledTimes(2)
    scope.stop()
    expect(first.release).toHaveBeenCalledOnce()
    visibility('hidden')
    visibility('visible')
    expect(request).toHaveBeenCalledTimes(2)
  })
})
