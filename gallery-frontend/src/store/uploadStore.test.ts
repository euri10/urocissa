import axios, { AxiosError, type AxiosProgressEvent, type AxiosResponse } from 'axios'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useModalStore } from './modalStore'
import { useUploadStore } from './uploadStore'
import { uploadResumable } from './resumableUpload'
import { useConfigStore } from './configStore'
import type { AppConfig } from '@/api/config'

vi.mock('@/route/routes', () => ({ default: { push: vi.fn() } }))

interface Deferred<T> {
  promise: Promise<T>
  resolve: (value: T) => void
  reject: (reason?: unknown) => void
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

function response(): AxiosResponse {
  return {} as AxiosResponse
}

function resumableResponse(offset: number, complete: boolean): AxiosResponse {
  return { ...response(), data: { offset, complete } }
}

function mediaFile(name: string, size = 8): File {
  return new File([new Uint8Array(size)], name, {
    type: name.endsWith('.mp4') ? 'video/mp4' : 'image/jpeg',
    lastModified: 1234
  })
}

function uploadedFileName(call: unknown[]): string | undefined {
  const body = call[1]
  if (!(body instanceof FormData)) return undefined
  const file = body.get('file')
  return file instanceof File ? file.name : undefined
}

describe('upload queue store', () => {
  it('uses the remembered owner default for drop/paste intake, with explicit choices winning', async () => {
    const post = vi.spyOn(axios, 'post').mockResolvedValue(response())
    vi.stubGlobal('localStorage', { getItem: () => 'false' })
    try {
      useConfigStore('mainId').config = { isAdmin: true, readOnlyMode: false, embeddingEnabled: true } as AppConfig
      const store = useUploadStore('mainId')
      store.enqueueFiles([mediaFile('dropped.jpg')])
      store.enqueueFiles([mediaFile('explicit.jpg')], { autotag: true })
      await vi.waitFor(() => { expect(post).toHaveBeenCalledTimes(2) })
      expect(post.mock.calls[0]?.[0]).toBe('/upload?autotag=false')
      expect(post.mock.calls[1]?.[0]).toBe('/upload?autotag=true')
    } finally {
      vi.unstubAllGlobals()
    }
  })
  it('snapshots explicit Auto-tag choices and strips them from share uploads', async () => {
    const post = vi.spyOn(axios, 'post').mockResolvedValue(response())
    const store = useUploadStore('mainId')
    const target = { autotag: false }
    store.enqueueFiles([mediaFile('off.jpg')], target)
    target.autotag = true
    store.enqueueFiles([mediaFile('on.jpg')], target)
    store.enqueueFiles([mediaFile('shared.jpg')], {
      autotag: false, share: { albumId: 'shared-album', shareId: 'share-id' }
    })
    await vi.waitFor(() => { expect(post).toHaveBeenCalledTimes(3) })
    expect(post.mock.calls[0]?.[0]).toBe('/upload?autotag=false')
    expect(post.mock.calls[1]?.[0]).toBe('/upload?autotag=true')
    expect(post.mock.calls[2]?.[0]).toBe('/upload?presigned_album_id_opt=shared-album')
    expect(store.items[2]?.target.autotag).toBeUndefined()
  })
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('rejects oversized files before sending or retrying and uploads valid files', async () => {
    const post = vi.spyOn(axios, 'post').mockResolvedValue(response())
    const config = useConfigStore('mainId')
    config.config = { isAdmin: true, limits: { file: '512MiB', 'data-form': '1GiB' } } as unknown as AppConfig
    const store = useUploadStore('mainId')
    const video = mediaFile('drone.mp4')
    Object.defineProperty(video, 'size', { value: 1_220_000_000 })
    store.enqueueFiles([video, mediaFile('small.jpg')])
    expect(store.items[0]?.errorReason).toBe('File exceeds the upload limit (512MiB)')
    store.retryItem(store.items[0]?.id ?? '')
    await vi.waitFor(() => { expect(store.items[0]?.status).toBe('error') })
    expect(post).toHaveBeenCalledTimes(1)
    config.config.limits = { file: '5GiB', 'data-form': '6GiB' }
    post.mockResolvedValueOnce(resumableResponse(video.size, true))
    store.retryItem(store.items[0]?.id ?? '')
    await vi.waitFor(() => { expect(store.items[0]?.status).toBe('success') })
    expect(post).toHaveBeenCalledTimes(2)
  })

  it('resumes a large owner upload from the confirmed server offset after retry', async () => {
    const part = 8 * 1024 * 1024
    const size = 4 * part + 1
    const video = mediaFile('drone.mp4', size)
    useConfigStore('mainId').config = { isAdmin: true, readOnlyMode: false } as AppConfig
    const store = useUploadStore('mainId')
    const post = vi.spyOn(axios, 'post')
      .mockResolvedValueOnce(resumableResponse(0, false))
      .mockResolvedValueOnce(resumableResponse(part, false))
      .mockRejectedValueOnce(new Error('connection lost'))
      // The second chunk reached disk even though its response never arrived.
      .mockResolvedValueOnce(resumableResponse(2 * part, false))
      .mockResolvedValueOnce(resumableResponse(3 * part, false))
      .mockResolvedValueOnce(resumableResponse(4 * part, false))
      .mockResolvedValueOnce(resumableResponse(size, false))
      .mockResolvedValueOnce(resumableResponse(size, true))
    store.enqueueFiles([video], { albums: [{ id: 'album' }], tags: ['travel'], autotag: false })
    await vi.waitFor(() => { expect(store.items[0]?.status).toBe('error') })
    const id = store.items[0]?.id ?? ''
    expect(post.mock.calls[1]?.[0]).toContain('/chunk?offset=0')
    expect(post.mock.calls[2]?.[0]).toContain('/chunk?offset=' + String(part))
    store.retryItem(id)
    await vi.waitFor(() => { expect(store.items[0]?.status).toBe('success') })
    expect(post.mock.calls[3]?.[0]).toBe(post.mock.calls[0]?.[0])
    expect(post.mock.calls[4]?.[0]).toContain('/chunk?offset=' + String(2 * part))
    expect(post.mock.calls[6]?.[1]).toBeInstanceOf(Blob)
    expect((post.mock.calls[6]?.[1] as Blob).size).toBe(1)
    expect(post.mock.calls[7]?.[0]).toContain('/finish')
    expect(store.items[0]?.loaded).toBe(size)
  })

  it('automatically rechecks confirmed bytes after a transient network error', async () => {
    const video = mediaFile('drone.mp4')
    const post = vi.spyOn(axios, 'post')
      .mockResolvedValueOnce(resumableResponse(0, false))
      .mockRejectedValueOnce(new AxiosError('Network Error', 'ERR_NETWORK'))
      .mockResolvedValueOnce(resumableResponse(video.size, false))
      .mockResolvedValueOnce(resumableResponse(video.size, true))
    await uploadResumable(video, 'upload-item-test', {}, new AbortController().signal, vi.fn())
    expect(post.mock.calls[0]?.[0]).toBe(post.mock.calls[2]?.[0])
    expect(post.mock.calls[3]?.[0]).toContain('/finish')
    expect(post.mock.calls.filter((call) => call[0].includes('/chunk'))).toHaveLength(1)
  })

  it('clearing a failed large upload discards the partial session', async () => {
    const video = mediaFile('drone.mp4')
    Object.defineProperty(video, 'size', { value: 40 * 1024 * 1024 })
    useConfigStore('mainId').config = { isAdmin: true, readOnlyMode: false } as AppConfig
    const store = useUploadStore('mainId')
    const post = vi.spyOn(axios, 'post')
      .mockRejectedValueOnce(new Error('connection lost'))
      .mockResolvedValue(response())
    store.enqueueFiles([video])
    await vi.waitFor(() => { expect(store.items[0]?.status).toBe('error') })
    store.clearIssues()
    expect(store.items).toHaveLength(0)
    expect(post.mock.calls[1]?.[0]).toContain('/discard')
  })

  it('also checks the request limit, including multipart overhead at the boundary', () => {
    const post = vi.spyOn(axios, 'post').mockResolvedValue(response())
    useConfigStore('mainId').config = { isAdmin: true, limits: { file: '2 GB', 'data-form': '1GB' } } as unknown as AppConfig
    const store = useUploadStore('mainId')
    const video = mediaFile('drone.mp4')
    Object.defineProperty(video, 'size', { value: 1_000_000_000 })
    store.enqueueFiles([video])
    expect(store.items[0]?.errorReason).toBe('File exceeds the upload limit (1GB)')
    expect(post).not.toHaveBeenCalled()
  })

  it('uploads one file at a time in strict FIFO order', async () => {
    const firstRequest = deferred<AxiosResponse>()
    const post = vi
      .spyOn(axios, 'post')
      .mockImplementationOnce(() => firstRequest.promise)
      .mockResolvedValue(response())
    const store = useUploadStore('mainId')

    store.enqueueFiles([mediaFile('first.jpg'), mediaFile('second.jpg')])

    await vi.waitFor(() => {
      expect(post).toHaveBeenCalledTimes(1)
    })
    expect(uploadedFileName(post.mock.calls[0] ?? [])).toBe('first.jpg')
    expect(store.items.map((item) => item.status)).toEqual(['uploading', 'pending'])

    firstRequest.resolve(response())

    await vi.waitFor(() => {
      expect(post).toHaveBeenCalledTimes(2)
    })
    expect(uploadedFileName(post.mock.calls[1] ?? [])).toBe('second.jpg')
    await vi.waitFor(() => {
      expect(store.successItems).toHaveLength(2)
    })
  })

  it('reports per-file progress and continues after an error', async () => {
    const secondRequest = deferred<AxiosResponse>()
    const post = vi
      .spyOn(axios, 'post')
      .mockRejectedValueOnce(new Error('first failed'))
      .mockImplementationOnce((_url, _body, config) => {
        config?.onUploadProgress?.({ loaded: 8, total: 8 } as AxiosProgressEvent)
        return secondRequest.promise
      })
    const store = useUploadStore('mainId')

    store.enqueueFiles([mediaFile('broken.jpg'), mediaFile('working.jpg')])

    await vi.waitFor(() => {
      expect(post).toHaveBeenCalledTimes(2)
    })
    expect(store.items[0]?.status).toBe('error')
    expect(store.items[0]?.errorReason).toBe('first failed')
    expect(store.items[1]?.status).toBe('processing')

    secondRequest.resolve(response())
    await vi.waitFor(() => {
      expect(store.items[1]?.status).toBe('success')
    })
    expect(store.currentRunProgressPercent).toBe(100)
  })

  it('cancels active and pending files without starting the pending request', async () => {
    const post = vi.spyOn(axios, 'post').mockImplementation((_url, _body, config) => {
      return new Promise<AxiosResponse>((_resolve, reject) => {
        config?.signal?.addEventListener?.(
          'abort',
          () => {
            reject(new Error('aborted'))
          },
          { once: true }
        )
      })
    })
    const store = useUploadStore('mainId')

    store.enqueueFiles([mediaFile('active.jpg'), mediaFile('queued.jpg')])
    await vi.waitFor(() => {
      expect(post).toHaveBeenCalledTimes(1)
    })

    const activeId = store.items[0]?.id
    const queuedId = store.items[1]?.id
    expect(activeId).toBeDefined()
    expect(queuedId).toBeDefined()
    if (activeId === undefined || queuedId === undefined) return

    store.cancelItem(queuedId)
    store.cancelItem(activeId)

    await vi.waitFor(() => {
      expect(store.currentRunIsComplete).toBe(true)
    })
    expect(store.items.map((item) => item.status)).toEqual(['canceled', 'canceled'])
    expect(post).toHaveBeenCalledTimes(1)
  })

  it('puts a retry at the end of the current FIFO queue', async () => {
    const secondRequest = deferred<AxiosResponse>()
    const post = vi
      .spyOn(axios, 'post')
      .mockRejectedValueOnce(new Error('retry me'))
      .mockImplementationOnce(() => secondRequest.promise)
      .mockResolvedValue(response())
    const store = useUploadStore('mainId')

    store.enqueueFiles([
      mediaFile('first.jpg'),
      mediaFile('second.jpg'),
      mediaFile('third.jpg')
    ])

    await vi.waitFor(() => {
      expect(post).toHaveBeenCalledTimes(2)
    })
    const failedId = store.items[0]?.id
    expect(failedId).toBeDefined()
    if (failedId === undefined) return
    store.retryItem(failedId)

    secondRequest.resolve(response())
    await vi.waitFor(() => {
      expect(post).toHaveBeenCalledTimes(4)
    })

    expect(post.mock.calls.map((call) => uploadedFileName(call))).toEqual([
      'first.jpg',
      'second.jpg',
      'third.jpg',
      'first.jpg'
    ])
  })

  it('does not reveal the summary panel for upload-page enqueue or retry actions', async () => {
    vi.spyOn(axios, 'post')
      .mockRejectedValueOnce(new Error('retry silently'))
      .mockResolvedValue(response())
    const store = useUploadStore('mainId')
    const modalStore = useModalStore('mainId')
    const silentSummary = { showSummaryPanel: false }

    store.enqueueFiles([mediaFile('page-upload.jpg')], undefined, silentSummary)
    expect(modalStore.showUploadModal).toBe(false)

    await vi.waitFor(() => {
      expect(store.issueItems).toHaveLength(1)
    })
    const failedId = store.issueItems[0]?.id
    expect(failedId).toBeDefined()
    if (failedId === undefined) return

    store.retryItem(failedId, silentSummary)
    expect(modalStore.showUploadModal).toBe(false)

    await vi.waitFor(() => {
      expect(store.successItems).toHaveLength(1)
    })

    store.enqueueFiles([mediaFile('home-drop.jpg')])
    expect(modalStore.showUploadModal).toBe(true)
  })

  it('defaults uploads to private and captures the publication choice per queued file', async () => {
    const firstRequest = deferred<AxiosResponse>()
    const post = vi.spyOn(axios, 'post')
      .mockImplementationOnce(() => firstRequest.promise)
      .mockResolvedValue(response())
    const store = useUploadStore('mainId')
    const target = { publishImmediately: true, tags: ['selected-tag'] }

    store.enqueueFiles([mediaFile('private.jpg')])
    store.enqueueFiles([mediaFile('public.jpg')], target)
    target.publishImmediately = false
    store.enqueueFiles([mediaFile('private-again.jpg')], target)
    firstRequest.resolve(response())

    await vi.waitFor(() => {
      expect(store.successItems).toHaveLength(3)
    })
    const urls = post.mock.calls.map((call) => new URL(call[0], 'https://example.test'))
    expect(urls.map((url) => url.searchParams.get('publish_immediately'))).toEqual([
      null, 'true', null
    ])
    expect(urls[1]?.searchParams.get('presigned_tags_opt')).toBe('["selected-tag"]')
    expect(store.items[1]?.target.publishImmediately).toBe(true)
  })

  it('never publishes a share upload even if its target requests publication', async () => {
    const post = vi.spyOn(axios, 'post').mockResolvedValue(response())
    const store = useUploadStore('mainId')

    store.enqueueFiles([mediaFile('shared-private.jpg')], {
      publishImmediately: true,
      share: { albumId: 'shared-album', shareId: 'share-id' }
    })

    await vi.waitFor(() => {
      expect(store.successItems).toHaveLength(1)
    })
    expect(post.mock.calls[0]?.[0]).toBe('/upload?presigned_album_id_opt=shared-album')
    expect(store.items[0]?.target.publishImmediately).toBeUndefined()
  })

  it('captures multiple album/tag presets, share context, and rejects unsupported files', async () => {
    const post = vi.spyOn(axios, 'post').mockResolvedValue(response())
    const store = useUploadStore('mainId')
    const target = {
      albums: [
        { id: 'album one', name: 'Holiday' },
        { id: 'album-two', name: 'Family' }
      ],
      tags: ['summer', 'favorite']
    }

    store.enqueueFiles([mediaFile('photo.jpg')], target)
    store.enqueueFiles([mediaFile('shared.jpg')], {
      albums: [{ id: 'shared-album', name: 'Shared' }],
      share: {
        albumId: 'shared-album',
        shareId: 'share-id',
        password: 'secret'
      }
    })
    store.enqueueFiles([mediaFile('notes.txt')])
    target.albums.push({ id: 'late-album', name: 'Too late' })
    target.tags.push('too-late')

    await vi.waitFor(() => {
      expect(store.successItems).toHaveLength(2)
    })
    expect(post).toHaveBeenCalledTimes(2)

    const presetUrl = new URL(String(post.mock.calls[0]?.[0]), 'https://example.test')
    expect(JSON.parse(presetUrl.searchParams.get('presigned_album_ids_opt') ?? '[]')).toEqual([
      'album one',
      'album-two'
    ])
    expect(JSON.parse(presetUrl.searchParams.get('presigned_tags_opt') ?? '[]')).toEqual([
      'summer',
      'favorite'
    ])
    expect(post.mock.calls[1]?.[0]).toBe(
      '/upload?presigned_album_id_opt=shared-album'
    )
    expect(post.mock.calls[1]?.[2]?.headers).toMatchObject({
      'x-album-id': 'shared-album',
      'x-share-id': 'share-id',
      'x-share-password': 'secret'
    })
    expect(store.issueItems).toHaveLength(1)
    expect(store.issueItems[0]?.errorReason).toBe('Unsupported file format')

    store.clearCompleted()
    store.clearIssues()
    expect(store.items).toHaveLength(0)
  })
})
