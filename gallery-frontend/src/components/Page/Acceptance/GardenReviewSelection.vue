<script setup lang="ts">
defineProps<{ disabled?: boolean }>()
const plant = defineModel<string>('plant', { required: true })
const teaching = defineModel<string>('teaching', { required: true })
const heldOut = defineModel<string>('heldOut', { required: true })
const separated = defineModel<boolean>('separated', { required: true })
</script>

<template>
  <v-alert type="info" color="on-surface" border="start" border-color="info" variant="tonal" class="mb-4">
    Choose 5 teaching and 5 held-out garden photos (up to 10 each). Use different dates, seasons and viewpoints when available; keep duplicate bursts in one split.
    Identify a real plant you know (for example rhubarb). Do not teach or correct held-out photos. This small sample measures this garden only.
    Paste photo links from the existing gallery, separated by spaces; only their photo IDs are retained here.
  </v-alert>
  <v-text-field v-model="plant" label="Plant you can identify" maxlength="100" :disabled="disabled" />
  <v-text-field v-model="teaching" label="5–10 teaching photo links" :disabled="disabled" />
  <v-text-field v-model="heldOut" label="5–10 held-out photo links" :disabled="disabled" />
  <v-checkbox v-model="separated" :disabled="disabled" label="I checked plant identity, date/season separation and duplicate bursts; the held-out target has never been taught." />
</template>
