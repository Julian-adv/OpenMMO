<script lang="ts">
  import MetricsError from './MetricsError.svelte'
  import { formatCount, formatDateTime, formatPercent } from './metrics'
  import type { MetricsResource } from './metricsResource.svelte'
  import type { PetMetrics } from './pets'
  import { getSection, intervalLabel } from './sections'

  let { resource }: { resource: MetricsResource<PetMetrics> } = $props()
  let { history: pets, loading, refreshing, error, refresh } = $derived(resource)
  const refreshText = intervalLabel(getSection('pets').intervalMs)
</script>

<section class="chart-panel hire-panel" aria-labelledby="pets-title" aria-busy={loading}>
  <div class="chart-heading">
    <div>
      <h2 id="pets-title">펫 입양 현황</h2>
      <p>현재 입양 상태 기준 · 계정 중복 제거 · 오프라인 캐릭터 포함 · 공식 NPC 제외</p>
    </div>
  </div>
  <MetricsError {error} until={pets?.until} {refreshing} {refresh} />
  {#if pets}
    <dl class="tiles">
      <div class="primary"><dt>입양한 펫</dt><dd>{formatCount(pets.total)}<small>마리</small></dd></div>
      <div><dt>펫 보유 계정</dt><dd>{formatCount(pets.accounts)}<small>계정</small></dd></div>
      <div><dt>캐릭터와 동행</dt><dd>{formatCount(pets.total - pets.boarded)}<small>마리</small></dd></div>
      <div><dt>보호소에 위탁</dt><dd>{formatCount(pets.boarded)}<small>마리</small></dd></div>
    </dl>

    {#if pets.total}
      <table aria-label="종류별 펫 입양 현황">
        <thead>
          <tr>
            <th scope="col">종류</th>
            <th scope="col" class="num">전체</th>
            <th scope="col" class="num">동행</th>
            <th scope="col" class="num">위탁</th>
            <th scope="col" class="num">입양 비중</th>
          </tr>
        </thead>
        <tbody>
          {#each pets.rows as row (row.label)}
            {@const share = row.total / pets.total * 100}
            <tr>
              <th scope="row">{row.label}</th>
              <td class="num strong">{formatCount(row.total)}</td>
              <td class="num">{formatCount(row.total - row.boarded)}</td>
              <td class="num">{formatCount(row.boarded)}</td>
              <td class="num">
                <div class="share">
                  <span aria-hidden="true"><i style:width={share + '%'}></i></span>
                  {formatPercent(share)}
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <div class="chart-empty" role="status">현재 입양된 펫이 없습니다.</div>
    {/if}
  {:else}
    <div class="chart-empty" role="status">
      {loading ? '펫 입양 현황을 불러오고 있어요' : '펫 입양 현황에 연결할 수 없어요'}
    </div>
  {/if}
  <div class="chart-footer">
    <span>{pets ? `${formatDateTime(pets.until)} KST 기준` : '기록 확인 중'}</span>
    <span>{refreshText}</span>
  </div>
</section>

<style>
  .chart-heading p { word-break: keep-all; line-height: 1.6; }
  .hire-panel table { min-width: 0; }
  .share { display: grid; grid-template-columns: 1fr 52px; align-items: center; }
  .share span { background: #edf1ee; border-radius: 4px; }
  .share i { display: block; height: 7px; border-radius: inherit; background: #168878; }
  @media (max-width: 600px) {
    .hire-panel .tiles { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
    .hire-panel .tiles > div { padding: 10px; }
    .hire-panel dd { font-size: clamp(18px, 5.5vw, 26px); }
    .hire-panel th, .hire-panel td { padding: 10px 3px; font-size: 11px; }
    .share { display: block; }
    .share span { display: none; }
  }
</style>
