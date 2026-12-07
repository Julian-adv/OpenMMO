<script lang="ts">
  import GoldAmount from './GoldAmount.svelte'
  import MetricsError from './MetricsError.svelte'
  import { formatCount, formatDateTime } from './metrics'
  import type { MetricsResource } from './metricsResource.svelte'
  import { endReasonLabel, estateSubtitle, shiftLabels, type MaidContractSummary, type MaidHireMetrics } from './maids'

  let { resource }: { resource: MetricsResource<MaidHireMetrics> } = $props()
  let { history: maids, loading, refreshing, error, refresh } = $derived(resource)
</script>

{#snippet contractTable(titleId: string, heading: string, countText: string, regionLabel: string, contracts: MaidContractSummary[], ended: boolean, emptyText: string)}
  <h3 id={titleId} class="sub-heading">{heading} <small>{countText}</small></h3>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="table-scroll" tabindex="0" role="region" aria-label={regionLabel}>
    <table aria-labelledby={titleId}>
      <thead>
        <tr>
          <th scope="col">고용주</th>
          <th scope="col">메이드</th>
          <th scope="col">근무조</th>
          {#if ended}<th scope="col">종료 사유</th>{/if}
          <th scope="col" class="num">근무</th>
          <th scope="col" class="num">부상자</th>
          <th scope="col" class="num">{ended ? '지급 일당' : '지급 · 보증금'}</th>
          <th scope="col">{ended ? '종료 시각' : '계약 시각'}</th>
        </tr>
      </thead>
      <tbody>
        {#each contracts as contract (contract.id)}
          {@const estate = estateSubtitle(contract)}
          {@const timestamp = ended ? contract.ended_at : contract.created_at}
          <tr>
            <th scope="row" class="name">
              {contract.owner_name ?? '—'}
              {#if estate}<span class="sub">{estate}</span>{/if}
            </th>
            <td class="name nowrap">
              {contract.maid_name ?? '—'}
              <span class:official={contract.official} class="tag">{contract.official ? '사무소 소속' : '지원자'}</span>
            </td>
            <td class="nowrap">{shiftLabels[contract.shift]}</td>
            {#if ended}<td class="nowrap">{endReasonLabel(contract.end_reason)}</td>{/if}
            <td class="num">
              <span class:strong={!ended}>{formatCount(contract.shifts_done)}/{formatCount(contract.days)}일</span>
              {#if contract.shifts_absent > 0}<span class="sub">결근 {formatCount(contract.shifts_absent)}회</span>{/if}
            </td>
            <td class="num">{contract.guests_total > 0 ? `${formatCount(contract.served_total)}/${formatCount(contract.guests_total)}` : '—'}</td>
            <td class="num">
              <span class="strong"><GoldAmount copper={contract.paid_total} /></span>
              {#if !ended}<span class="sub">보증금 <GoldAmount copper={contract.escrow} /></span>{/if}
            </td>
            <td class="nowrap">{timestamp !== null ? `${formatDateTime(timestamp)} KST` : '—'}</td>
          </tr>
        {:else}
          <tr><td colspan={ended ? 8 : 7} class="empty-row">{emptyText}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{/snippet}

<section class="chart-panel" aria-labelledby="maids-title" aria-busy={loading}>
  <div class="chart-heading">
    <div>
      <h2 id="maids-title">메이드 고용 현황</h2>
      <p>현재 메이드를 고용 중인 영지 주인 목록과 최근 종료된 계약</p>
    </div>
  </div>
  <MetricsError {error} until={maids?.until} {refreshing} {refresh} />
  {#if maids}
    <dl class="tiles">
      <div class="primary"><dt>현재 고용 중</dt><dd>{formatCount(maids.active_employers)}<small>명 · 계약 {formatCount(maids.active_contracts)}건</small></dd></div>
      <div><dt>사무소 소속</dt><dd>{formatCount(maids.official_contracts)}<small>건</small></dd></div>
      <div><dt>지원자 메이드</dt><dd>{formatCount(maids.applicant_contracts)}<small>건</small></dd></div>
      <div><dt>명부 지원자</dt><dd>{formatCount(maids.applicants)}<small>명</small></dd></div>
      <div><dt>누적 계약</dt><dd>{formatCount(maids.total_contracts)}<small>건</small></dd></div>
    </dl>

    {@render contractTable('maids-active-title', '현재 고용 중인 목록', `${formatCount(maids.active.length)}건`, '현재 메이드 고용 목록 표', maids.active, false, '현재 메이드를 고용 중인 영지가 없어요')}
    {@render contractTable('maids-recent-title', '최근 종료된 계약', `최신 ${formatCount(maids.recent_ended.length)}건`, '최근 종료된 메이드 계약 표', maids.recent_ended, true, '아직 종료된 계약이 없어요')}
  {:else}
    <div class="chart-empty" role="status">
      <strong>{loading ? '메이드 고용 현황을 불러오고 있어요' : '메이드 고용 현황에 연결할 수 없어요'}</strong>
      <p>{loading ? '잠시만 기다려 주세요.' : '연결이 복구되면 표가 자동으로 갱신됩니다.'}</p>
    </div>
  {/if}
  <div class="chart-footer">
    <span>{maids ? `${formatDateTime(maids.until)} KST 기준` : '기록 확인 중'}</span>
    <span>1시간 갱신</span>
  </div>
</section>

<style>
  .tiles { display: grid; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); gap: 12px; margin: 18px 0; }
  .tiles > div { padding: 14px; border: 1px solid #e2e9e5; border-radius: 12px; }
  .tiles .primary { background: #eaf3ef; border-color: #cfe3da; color: #166d5e; }
  dt { color: #74857d; font-size: 11px; font-weight: 500; }
  .primary dt { color: inherit; }
  dd { margin: 6px 0 0; font-size: 26px; font-weight: 600; font-variant-numeric: tabular-nums; }
  dd small { margin-left: 5px; color: #87968f; font-size: 11px; font-weight: 400; }
  .table-scroll { overflow: auto; margin: 18px 0; }
  table { width: 100%; min-width: 680px; border-collapse: collapse; font-size: 13px; }
  th, td { padding: 11px 12px; border-bottom: 1px solid #edf1ee; text-align: left; vertical-align: top; }
  thead th { background: #f6f8f7; color: #74857d; font-size: 11px; font-weight: 500; white-space: nowrap; }
  tbody tr:last-child > * { border-bottom: 0; }
  .name { min-width: 110px; font-weight: 500; overflow-wrap: anywhere; }
  .num { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .strong { font-weight: 600; }
  .nowrap { white-space: nowrap; }
  .sub { display: block; margin-top: 3px; color: #74857d; font-size: 11px; font-weight: 400; }
  .tag { display: inline-block; margin-left: 6px; padding: 1px 6px; border-radius: 999px; background: #edf1ee; color: #4f6158; font-size: 11px; font-weight: 500; vertical-align: 1px; }
  .tag.official { background: #eaf3ef; color: #166d5e; }
  .sub-heading { margin: 0; font-size: 13px; font-weight: 600; }
  .sub-heading small { margin-left: 6px; color: #74857d; font-size: 11px; font-weight: 400; }
  .empty-row { color: #74857d; text-align: center; }
  .chart-empty { min-height: 140px; }
</style>
