<script lang="ts">
  import { locale, t } from '../i18n'
  import { skillTooltip } from '../actions/skillTooltip'
  import { formatRemaining } from '../data/debuffPresentation'
  import { visibleAbilityBuffs } from '../stores/abilityStore'
  import { visibleMealBuffs } from '../stores/debuffStore'
  import {
    SOUP_EAT_WINDOW_MS,
    soupMsLeft,
    xpRecovery,
  } from '../stores/xpRecoveryStore'
  import {
    characterPanelTab,
    characterPanelVisible,
  } from '../stores/debugStore'

  function openStatus() {
    characterPanelTab.set('status')
    characterPanelVisible.set(true)
  }
</script>

{#each $visibleAbilityBuffs as buff (buff.id)}
  {@const name = $t(`ability.${buff.id}.name`)}
  {@const description = $t(`ability.${buff.id}.buffDescription`)}
  {@const time = formatRemaining(buff.remaining, $locale)}
  <button
    class="buff-badge"
    aria-label={$t('status.openBuff', { name, description, time })}
    use:skillTooltip={{ name, description }}
    onclick={openStatus}
  >
    <img src={buff.icon} alt="" width="20" height="20" />
    <span>{time}</span>
  </button>
{/each}

{#each $visibleMealBuffs as meal (meal.id)}
  <button
    class="buff-badge meal"
    aria-label={$t('status.openBuff', {
      name: meal.label,
      description: meal.note,
      time: meal.remaining,
    })}
    use:skillTooltip={{ name: meal.label, description: meal.note }}
    onclick={openStatus}
  >
    <span class="soup" aria-hidden="true">{meal.icon}</span>
    <span>{meal.remaining}</span>
  </button>
{/each}

{#if $xpRecovery}
  {@const active = $xpRecovery.buffSecsLeft > 0}
  {@const name = $t(active ? 'xpRecovery.buffTitle' : 'xpRecovery.title')}
  {@const time = formatRemaining(
    active
      ? $xpRecovery.buffSecsLeft * 1000
      : $soupMsLeft || SOUP_EAT_WINDOW_MS,
    $locale
  )}
  {@const amount = (
    active ? $xpRecovery.buffXpLeft : $xpRecovery.soupXp
  ).toLocaleString($locale)}
  {@const description = active
    ? $t('xpRecovery.buffDescription', { time, amount })
    : $t('xpRecovery.soupDescription', { amount, time })}
  <button
    class="buff-badge recovery"
    class:active
    aria-label={`${name}: ${description}`}
    use:skillTooltip={{ name, description }}
    onclick={openStatus}
  >
    <span class="soup" aria-hidden="true">🍲</span>
    <span>{active || $soupMsLeft > 0 ? `${name} ${time}` : name}</span>
  </button>
{/if}

<style>
  .buff-badge {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 25px;
    padding: 1px 8px 1px 2px;
    border: 1px solid rgba(242, 223, 169, 0.35);
    border-radius: 6px;
    background: rgba(20, 16, 10, 0.8);
    color: #f2dfa9;
    font:
      12px/1.4 system-ui,
      sans-serif;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    cursor: pointer;
  }

  .buff-badge img {
    border-radius: 3px;
    object-fit: cover;
  }

  .buff-badge span {
    min-width: 3ch;
    text-align: center;
  }

  .buff-badge:hover {
    border-color: rgba(242, 223, 169, 0.7);
    background: rgba(38, 30, 16, 0.9);
  }

  .buff-badge.recovery.active {
    border-color: rgba(140, 214, 140, 0.5);
    color: #c9f0c0;
  }

  .buff-badge .soup {
    min-width: 20px;
  }

  .buff-badge:focus-visible {
    outline: 2px solid #f2dfa9;
    outline-offset: 2px;
  }
</style>
