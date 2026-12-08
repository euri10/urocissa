export type Judgment = 'yes' | 'no' | 'uncertain'
export interface Suggestion { concept: string; label: string; judgment: Judgment | null }
export interface ReviewPhoto {
  hash: string; version: number; timestamp: number; role: string; enabled: boolean; pending: boolean
  before: Suggestion[]; after: Suggestion[] | null; seenBefore: boolean; seenAfter: boolean
}
export interface ReviewRound {
  id: string; kind: 'random' | 'garden'; capturedAt: number; model: string; vocabulary: string
  materializedAt: number; libraryRevision: number; population: number; plant: string
  separationConfirmed: boolean; afterCapturedAt: number | null; photos: ReviewPhoto[]
  feedback: string; effortSeconds: number
}

export function summary(photos: ReviewPhoto[], after = false) {
  let yes = 0, no = 0, uncertain = 0, labels = 0, seen = 0, covered = 0, pending = 0, off = 0
  for (const photo of photos) {
    const suggestions = after ? photo.after ?? [] : photo.before
    if (after ? photo.seenAfter : photo.seenBefore) seen++
    if (suggestions.length) covered++
    if (photo.pending) pending++
    if (!photo.enabled) off++
    labels += suggestions.length
    for (const tag of suggestions) {
      if (tag.judgment === 'yes') yes++
      if (tag.judgment === 'no') no++
      if (tag.judgment === 'uncertain') uncertain++
    }
  }
  const precision = yes + no > 0 ? yes / (yes + no) : null
  const lowerBound = labels > 0 ? yes / labels : null
  return { yes, no, uncertain, labels, seen, covered, pending, off, precision, lowerBound,
    pass: photos.length === 100 && seen === 100 && lowerBound !== null && lowerBound >= 0.85 }
}

export function photoIds(text: string, origin: string) {
  const ids: string[] = []
  let unrecognized = 0
  for (const value of text.split(/[\s,]+/).filter(Boolean)) {
    if (/^[0-9a-f]{64}$/.test(value)) {
      ids.push(value)
      continue
    }
    let id: string | undefined
    try {
      const url = new URL(value)
      // Nested album views end in the selected photo, not the album ID.
      if (url.origin === origin && !url.username && !url.password) {
        id = /\/view\/([0-9a-f]{64})\/?$/.exec(url.pathname)?.[1]
      }
    } catch { /* unrecognized entry */ }
    if (id !== undefined) ids.push(id)
    else unrecognized++
  }
  return { ids, unrecognized }
}

export function gardenSelection(teachingText: string, heldOutText: string, origin: string):
  { teaching: string[], heldOut: string[] } | { error: string } {
  const teaching = photoIds(teachingText, origin)
  const heldOut = photoIds(heldOutText, origin)
  for (const [group, selection] of [['Teaching', teaching], ['Held-out', heldOut]] as const) {
    const distinct = new Set(selection.ids).size
    if (selection.unrecognized) {
      return { error: `${group}: ${selection.unrecognized} unrecognized entries, ${distinct} distinct photos recognized. Paste photo viewer links from this gallery or photo IDs.` }
    }
    if (distinct !== selection.ids.length) {
      return { error: `${group}: remove duplicate selections (${distinct} distinct photos recognized).` }
    }
    if (distinct < 5 || distinct > 10) {
      return { error: `${group}: ${distinct} distinct photos recognized. Choose 5–10 distinct photos.` }
    }
  }
  const teachingIds = new Set(teaching.ids)
  if (heldOut.ids.some(id => teachingIds.has(id))) {
    return { error: 'A photo appears in both splits. Choose separate teaching and held-out photos.' }
  }
  return { teaching: teaching.ids, heldOut: heldOut.ids }
}
