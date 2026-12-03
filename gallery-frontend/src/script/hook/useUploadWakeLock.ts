import { computed, onScopeDispose, watch } from 'vue'
import { useConfigStore } from '@/store/configStore'
import { useUploadStore } from '@/store/uploadStore'

export function useUploadWakeLock(): void {
  if (typeof document === 'undefined' || typeof navigator === 'undefined' || !('wakeLock' in navigator)) {
    return
  }

  const configStore = useConfigStore('mainId')
  const uploadStore = useUploadStore('mainId')
  const active = computed(() =>
    configStore.isAdmin && uploadStore.uploadingItems.some((item) => item.target.share === undefined)
  )
  let held: WakeLockSentinel | undefined
  let requesting = false
  let refreshPending = false
  let disposed = false

  const shouldHold = () => !disposed && active.value && document.visibilityState === 'visible'

  function release(): void {
    const current = held
    held = undefined
    if (current !== undefined && !current.released) {
      void current.release().catch(() => undefined)
    }
  }

  async function refresh(): Promise<void> {
    if (!shouldHold()) {
      release()
      return
    }
    if (held !== undefined && !held.released) return
    if (requesting) {
      refreshPending = true
      return
    }

    requesting = true
    try {
      held = await navigator.wakeLock.request('screen')
      // Visibility, queue state or scope may have changed during the request.
      if (!shouldHold()) release()
    } catch {
      // The browser can deny or revoke a wake lock; uploads must continue.
    } finally {
      requesting = false
      // Retry only on a lifecycle change, not in a loop after denial/revocation.
      if (refreshPending) {
        refreshPending = false
        void refresh()
      }
    }
  }

  const onChange = () => { void refresh() }
  document.addEventListener('visibilitychange', onChange)
  watch(active, onChange, { immediate: true, flush: 'sync' })
  onScopeDispose(() => {
    disposed = true
    document.removeEventListener('visibilitychange', onChange)
    release()
  })
}
