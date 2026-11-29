import { describe, expect, it } from 'vitest'
import { render } from 'svelte/server'
import ClientKindCounts from './ClientKindCounts.svelte'

describe('client kind counts', () => {
  it('lists each kind with its own count and hides an empty other bucket', () => {
    const { body } = render(ClientKindCounts, { props: { kinds: { web_accounts: 12, agent_accounts: 4, mcp_accounts: 2, other_accounts: 0 } } })
    expect(body).toMatch(/MCP <strong>2<\/strong>/)
    expect(body).toMatch(/웹 접속 <strong>12<\/strong>/)
    expect(body).not.toContain('기타')
  })
})
