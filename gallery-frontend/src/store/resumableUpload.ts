import axios from 'axios'
import type { UploadTarget } from './uploadStore'

export const RESUMABLE_THRESHOLD = 32 * 1024 * 1024
const CHUNK_BYTES = 8 * 1024 * 1024
const MAX_RETRIES = 3

interface UploadStatus {
  offset: number
  complete: boolean
}

function validateStatus(value: unknown, size: number): UploadStatus {
  if (
    typeof value !== 'object' ||
    value === null ||
    !('offset' in value) ||
    typeof value.offset !== 'number' ||
    !('complete' in value) ||
    !Number.isSafeInteger(value.offset) ||
    value.offset < 0 ||
    value.offset > size ||
    typeof value.complete !== 'boolean' ||
    (value.complete && value.offset !== size)
  ) {
    throw new Error('Invalid resumable upload response')
  }
  return { offset: value.offset, complete: value.complete }
}

function retryable(error: unknown): boolean {
  if (!axios.isAxiosError(error) || axios.isCancel(error)) return false
  const status = error.response?.status
  return status === undefined || [408, 429, 502, 503, 504].includes(status)
}

function sessionUrl(id: string): string {
  return '/post/upload/resumable/' + id.replace(/^upload-item-/, '')
}

/** Clearing a failed item discards its partial data; expiry is the fallback. */
export async function discardResumable(id: string): Promise<void> {
  try {
    await axios.post(sessionUrl(id) + '/discard')
  } catch {
    // The server's bounded expiry handles an offline browser.
  }
}

/** A queue item keeps its ID across Retry; confirmed offsets belong to the server. */
export async function uploadResumable(
  file: File,
  id: string,
  target: UploadTarget,
  signal: AbortSignal,
  progress: (loaded: number, processing: boolean) => void
): Promise<void> {
  const base = sessionUrl(id)
  const request = {
    name: file.name,
    size: file.size,
    lastModified: file.lastModified,
    albumIds: target.albums?.map((album) => album.id) ?? [],
    tags: target.tags ?? [],
    publishImmediately: target.publishImmediately === true,
    autotag: target.autotag
  }
  let retries = 0

  for (;;) {
    try {
      signal.throwIfAborted()
      const start = await axios.post<UploadStatus>(base + '/start', request, { signal })
      let state = validateStatus(start.data, file.size)
      progress(state.offset, state.offset === file.size)
      if (state.complete) return

      while (state.offset < file.size) {
        const offset = state.offset
        const end = Math.min(offset + CHUNK_BYTES, file.size)
        const response = await axios.post<UploadStatus>(
          base + '/chunk?offset=' + String(offset),
          file.slice(offset, end),
          {
            signal,
            headers: { 'Content-Type': 'application/octet-stream' },
            onUploadProgress: (event) => {
              progress(Math.min(end, offset + event.loaded), false)
            }
          }
        )
        state = validateStatus(response.data, file.size)
        if (state.offset <= offset) throw new Error('Upload offset did not advance')
        retries = 0
        progress(state.offset, state.offset === file.size)
        if (state.complete) return
      }

      const finish = await axios.post<UploadStatus>(base + '/finish', undefined, { signal })
      if (!validateStatus(finish.data, file.size).complete) {
        throw new Error('Upload did not finish')
      }
      return
    } catch (error: unknown) {
      if (signal.aborted || !retryable(error) || retries >= MAX_RETRIES) throw error
      retries += 1
      // A lost response does not imply a lost chunk. Ask the server for its
      // confirmed offset before sending another body.
      await new Promise<void>((resolve) => {
        setTimeout(resolve, 1000 * 2 ** (retries - 1))
      })
    }
  }
}
