import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { unwrap } from './errors'
import type { components } from './schema'

export type AudioAnalysis = components['schemas']['AudioAnalysis']
export type SetAudioAnalysisInput = components['schemas']['SetAudioAnalysis']

const AUDIO_ANALYSIS = ['audio-analysis'] as const

/** The switch of the sound analysis, its hours and how far it is; kept fresh while it is on. */
export function useAudioAnalysis() {
  return useQuery({
    queryKey: AUDIO_ANALYSIS,
    queryFn: () => unwrap(api.GET('/api/v1/audio-analysis')),
    refetchInterval: (query) => (query.state.data?.on ? 10_000 : false),
  })
}

export function useSetAudioAnalysis() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: async (body: SetAudioAnalysisInput) => {
      // An answer still under way is from before the change.
      await client.cancelQueries({ queryKey: AUDIO_ANALYSIS })
      return unwrap(api.PUT('/api/v1/audio-analysis', { body }))
    },
    onSuccess: async (data) => {
      // So is one asked for meanwhile.
      await client.cancelQueries({ queryKey: AUDIO_ANALYSIS })
      client.setQueryData(AUDIO_ANALYSIS, data)
    },
  })
}
