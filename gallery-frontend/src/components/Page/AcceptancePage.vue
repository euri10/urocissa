<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import axios from 'axios'
import PageTemplate from './PageLayout/PageTemplate.vue'
import GardenReviewSelection from './Acceptance/GardenReviewSelection.vue'
import { useConfigStore } from '@/store/configStore'
import { getThumbnailSrc } from '@/script/utils/thumbnail'
import { gardenSelection, summary, type Judgment, type ReviewRound } from './Acceptance/review'

const route = useRoute()
const router = useRouter()
const config = useConfigStore('mainId')
const kind = computed(() => route.query.kind === 'garden' ? 'garden' : 'random')
const round = ref<ReviewRound | null>(null)
const index = ref(0)
const after = ref(false)
const busy = ref(false)
const error = ref('')
const newRoundOpen = ref(false)
const newRoundError = ref('')
const image = ref('')
const imageReady = ref(false)
const imageFailed = ref(false)
const choices = ref<(Judgment | null)[]>([])
const feedback = ref('')
const teaching = ref('')
const heldOut = ref('')
const plant = ref('')
const separated = ref(false)
const paused = ref(false)
const reviewedThisSitting = ref(0)
const started = ref(Date.now())
let generation = 0
let controller: AbortController | null = null
const current = computed(() => round.value?.photos[index.value])
const predictions = computed(() => after.value ? current.value?.after ?? [] : current.value?.before ?? [])
const held = computed(() => round.value?.photos.filter(photo => photo.role === 'heldOut') ?? [])
const evaluatedPhotos = computed(() => kind.value === 'garden' && after.value ? held.value : round.value?.photos ?? [])
const stats = computed(() => summary(evaluatedPhotos.value, after.value))
const baseline = computed(() => summary(held.value))
const learned = computed(() => summary(held.value, true))
const canSave = computed(() => !busy.value && imageReady.value && config.canWrite && choices.value.every(value => value !== null))
const date = (value: number) => new Date(value).toLocaleDateString()
const percent = (value: number | null) => value === null ? 'undefined (no judged labels)' : `${(value * 100).toFixed(1)}%`

async function load() {
  const active = ++generation
  controller?.abort()
  controller = new AbortController()
  newRoundOpen.value = false
  round.value = null
  busy.value = true
  error.value = ''
  try {
    const { data } = await axios.get<ReviewRound | null>('/get/acceptance-review', {
      params: { kind: kind.value }, signal: controller.signal, timeout: 10000
    })
    if (active !== generation) return
    round.value = data
    feedback.value = data?.feedback ?? ''
    after.value = false
    index.value = Math.max(0, data?.photos.findIndex(photo => !photo.seenBefore) ?? 0)
    started.value = Date.now()
    paused.value = false
    reviewedThisSitting.value = 0
  } catch {
    if (active === generation) error.value = 'Could not load the saved review. Sign in as owner and retry.'
  } finally { if (active === generation) busy.value = false }
}

async function start(newRound = false) {
  if (busy.value || !config.canWrite || (newRound && (!newRoundOpen.value || round.value?.kind !== kind.value))) return
  const validationError = newRound ? newRoundError : error
  validationError.value = ''
  let selection = { teaching: [] as string[], heldOut: [] as string[] }
  const garden = kind.value === 'garden'
  if (garden) {
    const parsed = gardenSelection(teaching.value, heldOut.value, location.origin)
    if ('error' in parsed) {
      validationError.value = parsed.error
      return
    }
    if (!plant.value.trim() || new TextEncoder().encode(plant.value.trim()).length > 100) {
      validationError.value = 'Enter a short plant name you can identify yourself.'
      return
    }
    if (!separated.value) {
      validationError.value = 'Confirm the teaching and held-out separation first.'
      return
    }
    selection = { teaching: parsed.teaching, heldOut: parsed.heldOut }
  }
  const active = generation
  error.value = ''
  busy.value = true
  try {
    const { data } = await axios.post<ReviewRound>('/post/acceptance-review', {
      kind: kind.value, ...selection, plant: garden ? plant.value.trim() : '',
      separationConfirmed: garden && separated.value,
      ...(newRound ? { newRound: true } : {})
    }, {
      timeout: 30000,
      // Render safe inline errors here; the global error handler logs Axios
      // errors including the submitted (private) photo IDs.
      headers: { 'x-silent-route-resource-error': 'true' }
    })
    if (active !== generation) return
    round.value = data
    index.value = Math.max(0, data.photos.findIndex(photo => !photo.seenBefore))
    feedback.value = data.feedback
    after.value = false
    paused.value = false
    reviewedThisSitting.value = 0
    started.value = Date.now()
  } catch (failure) {
    if (active !== generation) return
    const response = axios.isAxiosError<{ kind?: string, message?: string } | null | undefined>(failure) ? failure.response : undefined
    if (response?.status === 503 && response.data?.kind === 'Unavailable' && response.data.message === 'Review inputs are not ready') {
      error.value = 'Review is not ready. Check indexing and learning (including Suggested tags), then retry when complete.'
    } else if (garden && response?.status === 409 && response.data?.kind === 'Conflict' && response.data.message === 'Held-out target already taught') {
      error.value = 'At least one held-out photo already has feedback for the named plant. Choose held-out photos without that feedback.'
    } else if (axios.isAxiosError(failure) && !response && ['ERR_NETWORK', 'ECONNABORTED', 'ETIMEDOUT'].includes(failure.code ?? '')) {
      error.value = 'Could not confirm the start because of a connection problem or timeout. Check your connection and use Resume saved review before retrying.'
    } else {
      error.value = garden
        ? 'Could not confirm the garden start. Use Resume saved review first; if no round exists, check that the selected photos are available and held-out photos have no feedback for the named plant.'
        : 'Could not confirm the start. Use Resume saved review before retrying.'
    }
  } finally {
    if (active === generation) {
      newRoundOpen.value = false
      busy.value = false
    }
  }
}

async function save(uncertain = false) {
  if (!round.value || !current.value || busy.value || !imageReady.value || !config.canWrite) return
  if (!uncertain && !canSave.value) return
  const active = generation
  busy.value = true
  error.value = ''
  try {
    const { data } = await axios.put<ReviewRound>('/put/acceptance-review', {
      kind: kind.value, round: round.value.id, hash: current.value.hash, after: after.value,
      judgments: uncertain ? predictions.value.map(() => 'uncertain') : choices.value,
      feedback: feedback.value,
      effortSeconds: Math.min(86400, round.value.effortSeconds + Math.round((Date.now() - started.value) / 1000))
    }, { timeout: 10000 })
    if (active !== generation) return
    round.value = data
    started.value = Date.now()
    reviewedThisSitting.value++
    if (reviewedThisSitting.value >= 10) paused.value = true
    else move(1)
  } catch {
    if (active === generation) error.value = 'The decision was not confirmed saved. Retry; the same photo stays open.'
  } finally { if (active === generation) busy.value = false }
}

function move(delta: number) {
  if (!round.value) return
  let next = index.value + delta
  if (after.value) {
    while (next >= 0 && next < round.value.photos.length && round.value.photos[next]?.role !== 'heldOut') next += delta
  }
  if (next >= 0 && next < round.value.photos.length) index.value = next
}

async function captureAfter() {
  if (!round.value) return
  busy.value = true
  error.value = ''
  try {
    const { data } = await axios.put<ReviewRound>(`/put/acceptance-review/after/${round.value.id}`, null, { timeout: 30000 })
    round.value = data
    after.value = true
    index.value = data.photos.findIndex(photo => photo.role === 'heldOut')
    paused.value = false
    reviewedThisSitting.value = 0
    started.value = Date.now()
  } catch { error.value = 'Could not freeze the after sample. Review all baseline photos first and wait for learning to finish.' }
  finally { busy.value = false }
}

watch([current, after], async () => {
  const photo = current.value
  image.value = ''
  imageReady.value = false
  imageFailed.value = false
  choices.value = predictions.value.map(tag => tag.judgment)
  if (!photo) return
  const active = generation
  try {
    const { data } = await axios.get<{ data: { token: string } }>(`/get/resource/${photo.hash}`, { timeout: 10000, signal: controller?.signal })
    if (active === generation && current.value === photo) {
      image.value = `${getThumbnailSrc(photo.hash, photo.version)}?token=${encodeURIComponent(data.data.token)}`
    }
  } catch { if (active === generation && current.value === photo) imageFailed.value = true }
})
watch(newRoundOpen, opened => {
  if (!opened) return
  newRoundError.value = ''
  if (kind.value === 'garden') {
    plant.value = teaching.value = heldOut.value = ''
    separated.value = false
  }
})
watch(kind, load, { immediate: true })
onBeforeUnmount(() => { generation++; controller?.abort() })
</script>

<template>
  <PageTemplate preset="card">
    <template #content>
      <v-card v-if="config.isAdmin" flat>
        <v-card-item>
          <template #title><v-card-title class="pa-0 text-wrap">Auto tag acceptance review</v-card-title></template>
        </v-card-item>
        <v-card-subtitle class="px-4 text-wrap">Private evaluation · saved on this host · tags and learning are unchanged by your judgments</v-card-subtitle>
        <v-card-text>
          <v-sheet class="d-flex flex-wrap ga-2 mb-4">
            <v-btn :variant="kind === 'random' ? 'tonal' : 'text'" :disabled="busy" @click="router.push('/acceptance')">100 random photos</v-btn>
            <v-btn :variant="kind === 'garden' ? 'tonal' : 'text'" :disabled="busy" @click="router.push('/acceptance?kind=garden')">Garden held-out review</v-btn>
            <v-btn variant="text" :disabled="busy" @click="load">Resume saved review</v-btn>
            <v-dialog v-if="round && config.canWrite" v-model="newRoundOpen" max-width="600" scrollable :persistent="busy" aria-labelledby="acceptance-new-round-title">
              <template #activator="{ props }">
                <v-btn v-bind="props" variant="outlined" color="error" :disabled="busy">Start new round</v-btn>
              </template>
              <v-card>
                <v-card-item>
                  <template #title><v-card-title id="acceptance-new-round-title" class="pa-0 text-wrap">Start new {{ kind }} round?</v-card-title></template>
                </v-card-item>
                <v-progress-linear v-if="busy" indeterminate aria-label="Starting new round" />
                <v-card-text>
                  <v-alert type="warning" color="on-surface" border="start" border-color="warning" variant="tonal" class="mb-4">
                    The saved {{ kind }} round, including its review decisions, progress and UX feedback, will be replaced when the new round is created.
                    The other kind of round, User tags, tag confirmations and rejections, and learning will not change.
                  </v-alert>
                  <GardenReviewSelection
                    v-if="kind === 'garden'" v-model:plant="plant" v-model:teaching="teaching"
                    v-model:held-out="heldOut" v-model:separated="separated" :disabled="busy"
                  />
                </v-card-text>
                <v-alert v-if="newRoundError" type="error" color="on-surface" border="start" border-color="error" variant="tonal" class="mx-6 mb-2" :text="newRoundError" />
                <v-card-actions class="flex-wrap">
                  <v-btn :disabled="busy" @click="newRoundOpen = false">Cancel</v-btn>
                  <v-spacer />
                  <v-btn color="error" :disabled="busy || !config.canWrite || (kind === 'garden' && !separated)" :loading="busy" @click="start(true)">Replace saved {{ kind }} round</v-btn>
                </v-card-actions>
              </v-card>
            </v-dialog>
          </v-sheet>
          <v-progress-linear v-if="busy" indeterminate aria-label="Saving or loading review" class="mb-3" />
          <v-alert v-if="error" type="error" variant="tonal" class="mb-3" :text="error" />
          <template v-if="!round && !busy">
            <v-alert v-if="kind === 'random'" type="info" variant="tonal" class="mb-4">
              Freeze 100 randomly selected non-trashed photos and their current displayed Auto tags. Review 10 at a time; resume later without reshuffling.
              Yes means the label is correct, No means incorrect, and Uncertain preserves doubt. These judgments never confirm or reject a tag.
            </v-alert>
            <GardenReviewSelection
              v-else v-model:plant="plant" v-model:teaching="teaching"
              v-model:held-out="heldOut" v-model:separated="separated"
            />
            <v-btn color="primary" :disabled="!config.canWrite || (kind === 'garden' && !separated)" @click="start()">Freeze {{ kind === 'random' ? 'random sample' : 'garden baseline' }}</v-btn>
          </template>
          <template v-if="round">
            <v-alert type="info" variant="tonal" class="mb-3">
              {{ stats.seen }}/{{ evaluatedPhotos.length }} photos reviewed · {{ stats.covered }} with suggestions · {{ stats.labels }} labels ·
              {{ stats.yes }} correct / {{ stats.no }} incorrect / {{ stats.uncertain }} uncertain.
              Judged-label precision: {{ percent(stats.precision) }}. Conservative precision (uncertain and unreviewed labels count against it): {{ percent(stats.lowerBound) }}.
              {{ stats.off }} off / {{ stats.pending }} pending. {{ stats.pass && kind === 'random' ? '100-photo ≥85% precision criterion met for this frozen round.' : 'Acceptance remains pending.' }}
            </v-alert>
            <v-card-subtitle class="pa-0 text-wrap mb-3">
              Frozen {{ date(round.capturedAt) }} from {{ round.population }} photos. {{ round.model }} · {{ round.vocabulary }}.
              Review what the image actually shows; do not infer identity. Save and next also records a photo with no suggestions.
            </v-card-subtitle>
            <template v-if="kind === 'garden'">
              <v-alert type="warning" variant="tonal" class="mb-3">
                First judge and save baseline suggestions on every teaching and held-out photo. Then open only teaching photos in the gallery, use Info → Build concepts → Suggest concepts for this photo, and Confirm correct generic labels. Confirm the same exact plant name on every teaching photo, or use Add your own tag → Add tag if it is not listed.
                Accepted User tags may be visible on public photos. Return here when learning is up to date. A single example is insufficient for a classifier.
              </v-alert>
              <v-sheet class="d-flex flex-wrap ga-2 mb-3">
                <v-btn variant="outlined" :disabled="busy || !round.photos.every(photo => photo.seenBefore) || !!round.afterCapturedAt" @click="captureAfter">Freeze after learning</v-btn>
                <v-btn v-if="round.afterCapturedAt" variant="text" @click="after = !after; index = round!.photos.findIndex(photo => photo.role === 'heldOut')">{{ after ? 'Show baseline' : 'Review after learning' }}</v-btn>
              </v-sheet>
              <v-card-subtitle class="pa-0 text-wrap mb-3">Held-out baseline: {{ baseline.yes }} correct, {{ baseline.no }} incorrect, {{ baseline.uncertain }} uncertain / {{ baseline.labels }} labels. After: {{ learned.yes }} correct, {{ learned.no }} incorrect, {{ learned.uncertain }} uncertain / {{ learned.labels }} labels. Improvement is not assumed.</v-card-subtitle>
            </template>
            <v-alert v-if="paused" type="success" variant="tonal" class="mb-3">
              Ten photos saved. You can stop here and resume this same sample later.
              <v-btn variant="text" @click="paused = false; reviewedThisSitting = 0; started = Date.now(); move(1)">Continue next ten</v-btn>
            </v-alert>
            <v-row v-if="current && !paused">
              <v-col cols="12" md="7">
                <v-card-subtitle class="pa-0 text-wrap mb-2">Photo {{ index + 1 }} · {{ date(current.timestamp) }} · {{ current.role }} · {{ after ? 'after learning' : 'frozen baseline' }}</v-card-subtitle>
                <v-img v-if="image" :src="image" height="350" alt="Photo being evaluated" @load="imageReady = true" @error="imageFailed = true" />
                <v-alert v-if="imageFailed" type="error" variant="tonal" text="Photo unavailable. Do not guess. Retry the saved review after checking the gallery." />
                <v-btn variant="text" :href="`/all/view/${current.hash}`" target="_blank" rel="noopener">Open in existing viewer</v-btn>
              </v-col>
              <v-col cols="12" md="5">
                <v-list border rounded :lines="false" aria-label="Judge frozen suggestions">
                  <v-list-item v-for="(tag, position) in predictions" :key="tag.concept">
                    <v-list-item-title class="text-wrap mb-2">{{ tag.label }}</v-list-item-title>
                    <v-btn-toggle v-model="choices[position]" divided variant="outlined" density="compact" :disabled="busy" :aria-label="`Is ${tag.label} correct?`">
                      <v-btn value="yes" color="success">Yes</v-btn>
                      <v-btn value="no" color="error">No</v-btn>
                      <v-btn value="uncertain">Uncertain</v-btn>
                    </v-btn-toggle>
                  </v-list-item>
                  <v-list-item v-if="!predictions.length" :title="current.pending ? 'Pending when frozen' : !current.enabled ? 'Off when frozen' : 'No displayed Auto tags'" subtitle="Record this photo without inventing labels." />
                </v-list>
                <v-sheet class="d-flex flex-wrap ga-2 mt-3">
                  <v-btn color="primary" :disabled="!canSave" @click="save()">Save and next</v-btn>
                  <v-btn variant="text" :disabled="busy || !imageReady || !config.canWrite" @click="save(true)">Skip as uncertain</v-btn>
                  <v-btn variant="text" :disabled="busy || index === 0" @click="move(-1)">Previous</v-btn>
                  <v-btn variant="text" :disabled="busy || index >= round.photos.length - 1" @click="move(1)">Next</v-btn>
                </v-sheet>
              </v-col>
            </v-row>
            <v-text-field v-model="feedback" class="mt-4" maxlength="2000" label="UX feedback: effort, discoverability, plant identity or uncertainty (saved with next decision)" />
          </template>
        </v-card-text>
      </v-card>
    </template>
  </PageTemplate>
</template>
