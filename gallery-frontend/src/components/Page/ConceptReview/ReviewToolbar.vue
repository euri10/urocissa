<script setup lang="ts">
import type { PrefetchReturn } from '@/type/types'
import AutoTagLearning from '@/components/AutoTags/AutoTagLearning.vue'

defineProps<{
  summary: PrefetchReturn['conceptReview'] | null
  total: number
  selected: number
  selecting: boolean
  ready: boolean
  failed: boolean
  canWrite: boolean
  promotionBusy?: boolean
  promotionError?: string | null
}>()
const emit = defineEmits<{
  select: []
  all: []
  cancel: []
  confirm: []
  reject: []
  refresh: []
  pausePromotion: [paused: boolean]
}>()
</script>

<template>
  <v-sheet color="surface" class="pa-3" aria-label="Concept review controls">
    <v-card-item class="pa-0 pb-2">
      <template #title>
        <v-card-title class="pa-0 text-wrap text-break">{{ summary?.label ?? 'Concept review' }}</v-card-title>
      </template>
      <template #subtitle>
        <v-card-subtitle class="pa-0 text-wrap">
          {{ total }} {{ summary?.learningMode === 'suggested' ? 'unreviewed Suggested or promoted photos' : 'Auto-tagged photos' }} across the library, including Trash.
          {{ summary?.learningMode === 'suggested' ? '' : 'Least confident first.' }}
        </v-card-subtitle>
      </template>
    </v-card-item>
    <v-sheet v-if="summary?.learningMode === 'suggested'" color="transparent" class="d-flex flex-wrap align-center ga-2 mb-2" aria-live="polite">
      <template v-if="summary.promotion">
        <v-chip size="small" variant="outlined" :color="summary.promotion.promoted ? 'success' : undefined">
          {{ summary.promotion.promoted ? 'Auto · promoted' : 'Suggested only' }}
        </v-chip>
        <v-chip size="small" variant="outlined">{{ summary.promotion.accepted }} accepted</v-chip>
        <v-chip size="small" variant="outlined">{{ summary.promotion.rejected }} rejected</v-chip>
        <v-card-subtitle class="pa-0 text-wrap w-100">
          Promotion needs at least {{ summary.promotion.minimumReviews }} distinct reviewed photos and
          {{ summary.promotion.minimumPrecision }}% accepted. Only explicit reviews of this label count.
          {{ summary.promotion.accepted + summary.promotion.rejected === 0 ? 'No reviewed decisions yet.'
            : `Reviewed precision: ${Math.round(100 * summary.promotion.accepted / (summary.promotion.accepted + summary.promotion.rejected))}%. This is not a guarantee on new photos.` }}
          {{ summary.promotion.regressionHold ? 'Known regression: this label stays Suggested until its quality checks pass.'
            : summary.promotion.paused ? 'You paused promotion for this label.'
              : summary.promotion.promoted ? 'Other unreviewed occurrences can appear as Auto tags.'
                : 'Keep reviewing; this label has not passed the gate.' }}
        </v-card-subtitle>
        <v-btn
          variant="tonal" class="text-none" :loading="promotionBusy" :disabled="!canWrite || promotionBusy || summary.promotion.regressionHold"
          @click="emit('pausePromotion', !summary.promotion.paused)">
          {{ summary.promotion.paused ? 'Allow promotion again' : 'Keep this label Suggested' }}
        </v-btn>
        <v-card-subtitle class="pa-0 text-wrap w-100">Pausing changes only the automatic tier. Your User tags and photo rejections stay as they are.</v-card-subtitle>
      </template>
      <v-card-subtitle v-else class="pa-0 text-wrap w-100">Only labels actually emitted by Suggested can become Auto tags.</v-card-subtitle>
      <v-card-subtitle class="pa-0 text-wrap w-100">Authored Concept examples: {{ summary.positiveExamples }} positive · {{ summary.negativeExamples }} negative (not necessarily Suggested reviews).</v-card-subtitle>
      <v-alert v-if="promotionError" type="error" variant="tonal" density="compact" :text="promotionError" />
    </v-sheet>
    <v-sheet v-else-if="summary" color="transparent" class="d-flex flex-wrap ga-2 mb-2" aria-live="polite">
      <v-chip size="small" variant="outlined">{{ summary.positiveExamples < 5 ? `${summary.positiveExamples}/5` : summary.positiveExamples }} positive examples</v-chip>
      <v-chip size="small" variant="outlined">{{ summary.negativeExamples < 5 && summary.learningMode !== 'similarity' ? `${summary.negativeExamples}/5` : summary.negativeExamples }} negative examples</v-chip>
      <v-card-subtitle class="pa-0 text-wrap w-100">
        {{ summary.learningMode === 'learned' ? 'Learning from your confirmations and rejections.'
          : summary.learningMode === 'similarity' ? 'Matching photos close to your tagged examples. Each rejection tightens the match.'
          : summary.learningMode === 'builtin' ? 'Using built-in visual detection.'
          : summary.learningMode === 'inactive' && total > 0
            ? 'Direct learning is not active yet. Matches may come from more specific tags.'
          : summary.learningMode === 'inactive' && summary.positiveExamples < 5
            ? `Tag ${5 - summary.positiveExamples} more ${summary.positiveExamples === 4 ? 'photo' : 'photos'} to start suggesting similar matches.`
          : summary.learningMode === 'inactive' ? 'No automatic matches available for this Concept yet.'
          : 'Waiting for learning to update.' }}
        {{ summary.learningMode === 'similarity' ? ''
          : summary.positiveExamples >= 5 && summary.negativeExamples >= 5
            ? 'Enough examples for a learned classifier.' : 'Learning finer distinctions needs at least 5 positive and 5 negative examples.' }}
        Counts use photos with current embeddings.
      </v-card-subtitle>
    </v-sheet>
    <AutoTagLearning />
    <v-progress-linear v-if="!ready && !failed" indeterminate color="primary" aria-label="Loading Concept review" class="mb-2" />
    <v-sheet color="transparent" class="d-flex flex-wrap align-center ga-2">
      <v-btn v-if="!selecting" prepend-icon="mdi-checkbox-multiple-marked-outline" :disabled="!ready || total === 0 || !canWrite" @click="emit('select')">Select photos</v-btn>
      <template v-else>
        <v-btn variant="text" @click="emit('cancel')">Cancel selection</v-btn>
        <v-btn variant="text" :disabled="!ready || total === 0" @click="emit('all')">Select all</v-btn>
        <v-chip size="small">{{ selected }} selected</v-chip>
        <v-btn prepend-icon="mdi-check" color="primary" :disabled="!ready || selected === 0 || !canWrite" @click="emit('confirm')">Confirm selected</v-btn>
        <v-btn prepend-icon="mdi-close" color="error" variant="outlined" :disabled="!ready || selected === 0 || !canWrite" @click="emit('reject')">Reject selected</v-btn>
      </template>
      <v-btn prepend-icon="mdi-refresh" variant="text" @click="emit('refresh')">Refresh review</v-btn>
    </v-sheet>
    <v-alert v-if="!canWrite" type="info" variant="tonal" density="compact" class="mt-2" text="Read-only mode: you can review photos, but cannot confirm or reject tags." />
  </v-sheet>
</template>
