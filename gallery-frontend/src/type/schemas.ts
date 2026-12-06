// frontend/src/type/schemas.ts
import { z } from 'zod'
import { fixedBigRowHeight } from '@/type/constants'

export const AliasSchema = z.object({
  file: z.string(),
  modified: z.number(),
  scanTime: z.number()
})

export const displayElementSchema = z.object({
  displayWidth: z.number(),
  displayHeight: z.number(),
  displayTopPixelAccumulated: z.number().optional().default(0)
})

export const rowSchema = z.object({
  start: z.number(),
  end: z.number(),
  rowHeight: z.number().optional().default(fixedBigRowHeight),
  displayElements: z.array(displayElementSchema),
  topPixelAccumulated: z.number().default(0),
  rowIndex: z.number(),
  offset: z.number().optional().default(0)
})

export const rowWithOffsetSchema = z.object({
  row: rowSchema,
  offset: z.number(),
  windowWidth: z.number()
})

const BaseObjectRaw = z.object({
  id: z.string(),
  pending: z.boolean(),
  thumbhash: z.array(z.number()).nullable().optional().default(null),
  cacheVersion: z.number().int().nonnegative().max(0xffffffff).default(0),
  description: z.string().nullable().optional(),
  tags: z.array(z.string()).default([]),
  exifVec: z.record(z.string(), z.string()).default({}),
  isFavorite: z.boolean().default(false),
  isArchived: z.boolean().default(false),
  isTrashed: z.boolean().default(false),
  updateAt: z.number().default(0)
})

export const photoAudienceSchema = z.enum(['private', 'public'])

export const autoTagSchema = z.object({
  concept: z.string(),
  label: z.string(),
  confidence: z.number().min(0).max(1),
  displayed: z.boolean()
})

export const autoTagStatusSchema = z.object({
  autoTags: z.array(autoTagSchema),
  autoTagsEnabled: z.boolean(),
  autoTagsPending: z.boolean(),
  autoTagMode: z.literal('suggested').optional()
})

// 1. Image Schema
const ImageSchemaRaw = BaseObjectRaw.extend({
  autoTags: z.array(autoTagSchema).optional(),
  autoTagsEnabled: z.boolean().optional(),
  autoTagsPending: z.boolean().optional(),
  autoTagMode: z.literal('suggested').optional(),
  type: z.literal('image'),
  audience: photoAudienceSchema.optional(),
  width: z.number(),
  height: z.number(),
  ext: z.string(),
  size: z.number(),
  phash: z.array(z.number()).nullable().optional().default([]),
  albums: z.array(z.string()).default([]),
  alias: z.array(AliasSchema).default([])
}).transform((data) => ({
  type: 'image' as const,
  ...(data.autoTags === undefined ? {} : { autoTags: data.autoTags }),
  ...(data.autoTagsEnabled === undefined ? {} : { autoTagsEnabled: data.autoTagsEnabled }),
  ...(data.autoTagsPending === undefined ? {} : { autoTagsPending: data.autoTagsPending }),
  ...(data.autoTagMode === undefined ? {} : { autoTagMode: data.autoTagMode }),
  ...(data.audience === undefined ? {} : { audience: data.audience }),
  id: data.id,
  width: data.width,
  height: data.height,
  ext: data.ext,
  size: data.size,
  tags: data.tags,
  exif: data.exifVec,
  phash: data.phash,
  thumbhash: data.thumbhash,
  cacheVersion: data.cacheVersion,
  pending: data.pending,
  albums: data.albums,
  alias: data.alias,
  description: data.description,
  isFavorite: data.isFavorite,
  isArchived: data.isArchived,
  isTrashed: data.isTrashed,
  updateAt: data.updateAt
}))

// 2. Video Schema
const VideoSchemaRaw = BaseObjectRaw.extend({
  type: z.literal('video'),
  audience: photoAudienceSchema.optional(),
  width: z.number(),
  height: z.number(),
  ext: z.string(),
  size: z.number(),
  duration: z.number().default(0),
  albums: z.array(z.string()).default([]),
  alias: z.array(AliasSchema).default([])
}).transform((data) => ({
  type: 'video' as const,
  ...(data.audience === undefined ? {} : { audience: data.audience }),
  id: data.id,
  width: data.width,
  height: data.height,
  ext: data.ext,
  size: data.size,
  duration: data.duration,
  tags: data.tags,
  exif: data.exifVec,
  thumbhash: data.thumbhash,
  cacheVersion: data.cacheVersion,
  pending: data.pending,
  albums: data.albums,
  alias: data.alias,
  description: data.description,
  isFavorite: data.isFavorite,
  isArchived: data.isArchived,
  isTrashed: data.isTrashed,
  updateAt: data.updateAt
}))

// 3. Album Schema
const AlbumSchemaRaw = BaseObjectRaw.extend({
  type: z.literal('album'),
  audience: z.enum(['private', 'public']).default('private'),
  title: z.string().nullable(),
  startTime: z.number().nullable(),
  endTime: z.number().nullable(),
  lastModifiedTime: z.number(),
  cover: z.string().nullable(),
  itemCount: z.number(),
  itemSize: z.number(),
  shareList: z.record(z.string(), z.any()).default({})
}).transform((data) => ({
  type: 'album' as const,
  audience: data.audience,
  id: data.id,
  title: data.title,
  startTime: data.startTime,
  endTime: data.endTime,
  lastModifiedTime: data.lastModifiedTime,
  cover: data.cover,
  thumbhash: data.thumbhash,
  cacheVersion: data.cacheVersion,
  tags: data.tags,
  itemCount: data.itemCount,
  itemSize: data.itemSize,
  pending: data.pending,
  description: data.description,
  isFavorite: data.isFavorite,
  isArchived: data.isArchived,
  isTrashed: data.isTrashed,
  updateAt: data.updateAt,
  shareList: data.shareList
}))

export const BackendDataParser = z.union([ImageSchemaRaw, VideoSchemaRaw, AlbumSchemaRaw])

export const prefetchSchema = z.object({
  timestamp: z.number(),
  dataLength: z.number(),
  locateTo: z.number().nullable()
})

export const ShareSchema = z.object({
  url: z.string().max(64),
  description: z.string(),
  password: z.string().nullable(),
  showMetadata: z.boolean(),
  showDownload: z.boolean(),
  showUpload: z.boolean(),
  exp: z.number()
})

export const ResolvedShareSchema = z.object({
  share: ShareSchema,
  albumId: z.string().max(64),
  albumTitle: z.string().nullable()
})

export const suggestionPromotionSchema = z.object({
  accepted: z.number().int().nonnegative(),
  rejected: z.number().int().nonnegative(),
  minimumReviews: z.number().int().positive(),
  minimumPrecision: z.number().int().min(0).max(100),
  paused: z.boolean(),
  regressionHold: z.boolean(),
  promoted: z.boolean()
})

export const conceptReviewSchema = z.object({
  concept: z.string(),
  label: z.string(),
  positiveExamples: z.number().int().nonnegative(),
  negativeExamples: z.number().int().nonnegative(),
  learningMode: z.enum(['pending', 'inactive', 'builtin', 'similarity', 'learned', 'suggested']).optional(),
  promotion: suggestionPromotionSchema.optional()
})

export const prefetchReturnSchema = z
  .object({
    prefetch: prefetchSchema,
    token: z.string(),
    resolvedShareOpt: ResolvedShareSchema.nullable(),
    semanticSearch: z.object({
      selection: z.string(),
      indexedPhotos: z.number().int().nonnegative(),
      pendingPhotos: z.number().int().nonnegative()
    }).optional(),
    conceptReview: conceptReviewSchema.optional()
  })
  .transform((data) => ({
    prefetch: data.prefetch,
    token: data.token,
    resolvedShare: data.resolvedShareOpt,
    ...(data.semanticSearch === undefined ? {} : { semanticSearch: data.semanticSearch }),
    ...(data.conceptReview === undefined ? {} : { conceptReview: data.conceptReview })
  }))

export const scrollbarDataSchema = z.object({
  index: z.number(),
  year: z.number(),
  month: z.number()
})

export const facetValueInfoSchema = z.object({
  value: z.string(),
  count: z.number().int().nonnegative(),
  userCount: z.number().int().nonnegative().optional(),
  autoCount: z.number().int().nonnegative().optional(),
  suggestedCount: z.number().int().nonnegative().optional()
})

export const searchFacetsSchema = z.object({
  tags: z.array(facetValueInfoSchema),
  makes: z.array(facetValueInfoSchema),
  models: z.array(facetValueInfoSchema)
})

export const savedSearchContextSchema = z.enum([
  'home',
  'all',
  'favorite',
  'archived',
  'trashed',
  'albums',
  'videos'
])

export const gallerySortOrderSchema = z.enum(['descending', 'ascending', 'random', 'relevance'])

const savedSearchNameSchema = z
  .string()
  .trim()
  .min(1)
  .refine((value) => Array.from(value).length <= 80, {
    message: 'Saved search name must be 80 characters or fewer'
  })

const savedSearchQuerySchema = z
  .string()
  .trim()
  .min(1)
  .refine((value) => Array.from(value).length <= 4096, {
    message: 'Saved search query must be 4096 characters or fewer'
  })

export const savedSearchSchema = z.object({
  id: z.uuid(),
  name: savedSearchNameSchema,
  context: savedSearchContextSchema,
  query: savedSearchQuerySchema,
  sortOrder: gallerySortOrderSchema.default('descending')
})

export const savedSearchListSchema = z.array(savedSearchSchema).max(50)

export const albumInfoSchema = z
  .object({
    albumId: z.string(),
    albumName: z.string().nullable(),
    audience: z.enum(['private', 'public']).default('private'),
    hasPrivatePhotos: z.boolean().default(false),
    shareList: z.record(z.string(), ShareSchema)
  })
  .transform((albumData) => ({
    albumId: albumData.albumId,
    albumName: albumData.albumName,
    audience: albumData.audience,
    hasPrivatePhotos: albumData.hasPrivatePhotos,
    shareList: new Map(Object.entries(albumData.shareList)),
    displayName: albumData.albumName ?? 'Untitled'
  }))

export const databaseTimestampSchema = z.object({
  abstractData: BackendDataParser,
  timestamp: z.number(),
  token: z.string(),
  audience: photoAudienceSchema.optional()
}).transform(({ audience, ...record }) => ({
  ...record,
  abstractData: record.abstractData.type !== 'album' && audience !== undefined
    ? { ...record.abstractData, audience }
    : record.abstractData
}))

export const routeResourceSnapshotSchema = z.object({
  prefetch: prefetchSchema,
  token: z.string(),
  data: databaseTimestampSchema
})

export const SubRowSchema = z.object({
  displayElements: z.array(displayElementSchema)
})

export const PublicConfigSchema = z.object({
  embeddingEnabled: z.boolean().default(false),
  address: z.string(),
  port: z.number(),
  limits: z.record(z.string(), z.string()), // HashMap<String, String>
  syncPaths: z.array(z.string()), // HashSet<PathBuf> deserializes to array
  discordHookUrl: z.string().nullable().optional(),
  readOnlyMode: z.boolean(),
  disableImg: z.boolean(),
  writeBehind: z
    .object({
      flushIntervalMs: z.number().int().min(100).max(60_000),
      softLimitMiB: z.number().int().positive(),
      hardLimitMiB: z.number().int().max(256)
    })
    .refine((value) => value.softLimitMiB < value.hardLimitMiB, {
      message: 'Soft write-behind limit must be below hard limit'
    })
})



export const TokenResponseSchema = z.object({
  token: z.string()
})

export const serverErrorSchema = z.object({
  kind: z.string().optional(),
  message: z.string().optional(),
  status: z.string().optional(),
  context: z.array(z.string()).optional(),
  error: z.string().optional(),
  chain: z.array(z.string()).optional()
})
