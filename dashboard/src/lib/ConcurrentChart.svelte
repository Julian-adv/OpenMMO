<script lang="ts">
  import ConnectionBreakdown from './ConnectionBreakdown.svelte'
  import HistoryChart from './HistoryChart.svelte'
  import { connectionKinds, formatCount, linePath, type ChartMarker, type ConcurrentHistory, type HistorySample, type Sample } from './metrics'

  let { history, peak, markers = [] }: { history: ConcurrentHistory; peak: number | null; markers?: ChartMarker[] } = $props()
  let averaged = $derived(history.sample_interval_seconds > 60)
  let visibleKinds = $derived(connectionKinds.filter((kind) => kind.key !== 'other_accounts' || history.samples.some((sample) => sample.other_accounts > 0)))

  let hasIps = $derived(history.samples.some((sample) => sample.ip_count !== null))
  const withIps = (samples: HistorySample[]) => samples.filter((sample) => sample.ip_count !== null)

  function stackHeight(sample: Sample, layer: number) {
    if (layer === connectionKinds.length - 1) return sample.accounts
    return connectionKinds.slice(0, layer + 1).reduce((total, kind) => total + sample[kind.key], 0)
  }

  function area(samples: Sample[], layer: number, x: (timestamp: number) => number, y: (accounts: number) => number) {
    const upper = samples.map((sample, index) => `${index === 0 ? 'M' : 'L'}${x(sample.timestamp)},${y(stackHeight(sample, layer))}`)
    const lower = samples.map((sample) => `L${x(sample.timestamp)},${y(stackHeight(sample, layer - 1))}`).reverse()
    return `${upper.join(' ')} ${lower.join(' ')} Z`
  }
</script>

<HistoryChart {history} peak={averaged ? null : peak} {markers} value={(sample) => sample.accounts} legend={averaged ? '평균 접속 계정 수' : '접속 계정 수'} legendLabel={averaged ? '평균 합계' : '합계'} valueLabel={averaged ? '계정 합계 (평균)' : '계정 합계'}>
  {#snippet layers(segment, x, y)}
    {#each connectionKinds as kind, layer (kind.key)}
      {#if segment.length > 1}
        <path d={area(segment, layer, x, y)} fill={kind.color} fill-opacity="0.45" />
      {:else}
        <line x1={x(segment[0].timestamp)} x2={x(segment[0].timestamp)} y1={y(stackHeight(segment[0], layer - 1))} y2={y(stackHeight(segment[0], layer))} stroke={kind.color} stroke-width="5" stroke-opacity="0.45" />
      {/if}
    {/each}
    {@const ipSamples = withIps(segment)}
    {#if ipSamples.length > 1}
      <path d={linePath(ipSamples, (sample) => sample.ip_count!, x, y)} fill="none" class="ip-line" />
    {:else if ipSamples.length === 1}
      <circle cx={x(ipSamples[0].timestamp)} cy={y(ipSamples[0].ip_count!)} r="3" fill="#c2476b" />
    {/if}
  {/snippet}
  {#snippet detail(selected)}
    {#if selected.ip_count !== null}<span>IP 기준 {formatCount(selected.ip_count)}개{averaged ? ' (평균)' : ''}</span>{/if}
    <ConnectionBreakdown sample={selected} />
    {#if averaged}<span>{selected.sample_count.toLocaleString('ko-KR')}개 기록의 평균</span>{/if}
  {/snippet}
  {#snippet legends()}
    {#if hasIps}<span class="legend"><i class="ip-line"></i>{averaged ? '평균 IP 수' : 'IP 수'}</span>{/if}
    {#each visibleKinds as kind (kind.key)}
      <span class="legend"><i style:background={kind.color}></i>{kind.label}</span>
    {/each}
  {/snippet}
</HistoryChart>
