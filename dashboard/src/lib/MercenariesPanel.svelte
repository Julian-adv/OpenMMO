<script lang="ts">
  import GoldAmount from './GoldAmount.svelte'
  import MetricsError from './MetricsError.svelte'
  import { formatCount, formatDateTime } from './metrics'
  import type { MetricsResource } from './metricsResource.svelte'
  import { endReasonLabel, escortPercent, mercenarySubtitle, type MercenaryContractSummary, type MercenaryHireMetrics } from './mercenaries'
  import { getSection, intervalLabel } from './sections'

  let { resource }: { resource: MetricsResource<MercenaryHireMetrics> } = $props()
  let { history: mercenaries, loading, refreshing, error, refresh } = $derived(resource)
  const refreshText = intervalLabel(getSection('mercenaries').intervalMs)
</script>

{#snippet contractTable(titleId: string, heading: string, countText: string, regionLabel: string, contracts: MercenaryContractSummary[], ended: boolean, emptyText: string)}
  <h3 id={titleId} class="sub-heading">{heading} <small>{countText}</small></h3>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="table-scroll" tabindex="0" role="region" aria-label={regionLabel}>
    <table aria-labelledby={titleId}>
      <thead>
        <tr>
          <th scope="col">고용주</th>
          <th scope="col">용병</th>
          {#if ended}<th scope="col">종료 사유</th>{/if}
          <th scope="col" class="num">동행 판정</th>
          <th scope="col" class="num">{ended ? '정산 보수' : '예치금 · 수수료'}</th>
          <th scope="col">{ended ? '종료 시각' : '시작 · 종료 예정'}</th>
        </tr>
      </thead>
      <tbody>
        {#each contracts as contract (contract.id)}
          {@const subtitle = mercenarySubtitle(contract)}
          <tr>
            <th scope="row" class="name">
              {contract.employer_name ?? '—'}
              {#if contract.employer_level !== null}<span class="sub">Lv.{formatCount(contract.employer_level)}</span>{/if}
            </th>
            <td class="name nowrap">
              {contract.mercenary_name ?? '—'}
              <span class:official={contract.official} class="tag">{contract.official ? '사무소 소속' : '지원자'}</span>
              {#if subtitle}<span class="sub">{subtitle}</span>{/if}
            </td>
            {#if ended}<td class="nowrap">{endReasonLabel(contract.end_reason)}</td>{/if}
            <td class="num">
              <span class:strong={!ended}>{formatCount(contract.escorted_ticks)}/{formatCount(contract.total_ticks)}회</span>
              <span class="sub">{escortPercent(contract)}%</span>
            </td>
            <td class="num">
              {#if contract.official && contract.escrow === 0}
                <span class="strong">첫 고용 무료</span>
              {:else}
                <span class="strong"><GoldAmount copper={ended ? contract.paid_total : contract.escrow} /></span>
              {/if}
              {#if ended && contract.escrow > 0}
                <span class="sub">계약금 <GoldAmount copper={contract.escrow} />{#if contract.fee > 0} · 수수료 <GoldAmount copper={contract.fee} />{/if}</span>
              {:else if contract.fee > 0}
                <span class="sub">수수료 <GoldAmount copper={contract.fee} /></span>
              {/if}
            </td>
            <td class="nowrap">
              {#if ended}
                {contract.ended_at !== null ? `${formatDateTime(contract.ended_at)} KST` : '—'}
                <span class="sub">시작 {formatDateTime(contract.started_at)} KST</span>
              {:else}
                {formatDateTime(contract.started_at)} KST
                <span class="sub">만료 {formatDateTime(contract.ends_at)} KST</span>
              {/if}
            </td>
          </tr>
        {:else}
          <tr><td colspan={ended ? 6 : 5} class="empty-row">{emptyText}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
{/snippet}

<section class="chart-panel hire-panel" aria-labelledby="mercenaries-title" aria-busy={loading}>
  <div class="chart-heading">
    <div>
      <h2 id="mercenaries-title">용병 고용 현황</h2>
      <p>현재 용병을 고용 중인 모험가 목록과 최근 종료된 계약</p>
    </div>
  </div>
  <MetricsError {error} until={mercenaries?.until} {refreshing} {refresh} />
  {#if mercenaries}
    <dl class="tiles">
      <div class="primary"><dt>현재 고용 중</dt><dd>{formatCount(mercenaries.active_employers)}<small>명 · 계약 {formatCount(mercenaries.active_contracts)}건</small></dd></div>
      <div><dt>사무소 소속</dt><dd>{formatCount(mercenaries.official_contracts)}<small>건</small></dd></div>
      <div><dt>지원자 용병</dt><dd>{formatCount(mercenaries.applicant_contracts)}<small>건</small></dd></div>
      <div><dt>명부 지원자</dt><dd>{formatCount(mercenaries.applicants)}<small>명</small></dd></div>
      <div><dt>누적 계약</dt><dd>{formatCount(mercenaries.total_contracts)}<small>건</small></dd></div>
    </dl>

    {@render contractTable('mercenaries-active-title', '현재 고용 중인 목록', `${formatCount(mercenaries.active.length)}건`, '현재 용병 고용 목록 표', mercenaries.active, false, '현재 용병을 고용 중인 모험가가 없어요')}
    {@render contractTable('mercenaries-recent-title', '최근 종료된 계약', `최신 ${formatCount(mercenaries.recent_ended.length)}건`, '최근 종료된 용병 계약 표', mercenaries.recent_ended, true, '아직 종료된 계약이 없어요')}
  {:else}
    <div class="chart-empty" role="status">
      <strong>{loading ? '용병 고용 현황을 불러오고 있어요' : '용병 고용 현황에 연결할 수 없어요'}</strong>
      <p>{loading ? '잠시만 기다려 주세요.' : '연결이 복구되면 표가 자동으로 갱신됩니다.'}</p>
    </div>
  {/if}
  <div class="chart-footer">
    <span>{mercenaries ? `${formatDateTime(mercenaries.until)} KST 기준` : '기록 확인 중'}</span>
    <span>{refreshText}</span>
  </div>
</section>
