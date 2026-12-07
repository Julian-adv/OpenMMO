import { SvelteURLSearchParams } from 'svelte/reactivity'
import type { Hours } from './metrics'
import { useDashboardAuth } from './auth.svelte'

export interface MetricsResource<T> {
  readonly history: T | null
  readonly refreshing: boolean
  readonly error: string
  readonly loading: boolean
  refresh(): void
}

export interface MetricsResourceOptions {
  errorLabel?: string
  getQuery?: () => Record<string, string>
  intervalMs?: number
  isActive?: () => boolean
}

export function createMetricsResource<T, H extends Hours | undefined>(
  getHours: () => H,
  endpoint: string,
  parse: (value: unknown, hours: H, query: Record<string, string>) => T,
  options: MetricsResourceOptions = {},
): MetricsResource<T> {
  const {
    errorLabel = '접속 현황',
    getQuery = () => ({}),
    intervalMs = 3_600_000,
    isActive = () => true,
  } = options
  const auth = useDashboardAuth()
  let history = $state<T | null>(null)
  let refreshing = $state(false)
  let error = $state('')
  let refresh = () => {}
  let lastUrl = ''
  const active = $derived(isActive())

  $effect(() => {
    if (!active) {
      refresh = () => {}
      refreshing = false
      return
    }
    const hours = getHours()
    const query = getQuery()
    const params = new SvelteURLSearchParams(query)
    if (hours !== undefined) params.set('hours', String(hours))
    const url = `/api/metrics/${endpoint}${params.size ? `?${params}` : ''}`
    if (url !== lastUrl) {
      lastUrl = url
      history = null
      error = ''
    }
    let stopped = false
    let controller: AbortController | null = null

    async function update() {
      if (controller) return
      const request = new AbortController()
      controller = request
      refreshing = true
      const timeout = window.setTimeout(() => request.abort(), 10000)
      try {
        const response = await auth.fetch(url, { signal: request.signal })
        if (!response.ok) throw new Error(`HTTP ${response.status}`)
        const data = parse(await response.json(), hours, query)
        if (!stopped) {
          history = data
          error = ''
        }
      } catch {
        if (!stopped) error = `${errorLabel}을 불러오지 못했어요. 잠시 후 다시 시도해 주세요.`
      } finally {
        window.clearTimeout(timeout)
        controller = null
        if (!stopped) refreshing = false
      }
    }

    refresh = () => { void update() }
    void update()
    let timer: number
    function scheduleRefresh() {
      timer = window.setTimeout(() => {
        void update()
        scheduleRefresh()
      }, intervalMs - Date.now() % intervalMs + 5000)
    }
    scheduleRefresh()
    return () => {
      stopped = true
      window.clearTimeout(timer)
      controller?.abort()
    }
  })

  return {
    get history() { return history },
    get refreshing() { return refreshing },
    get error() { return error },
    get loading() { return history === null && !error },
    refresh() { refresh() },
  }
}
