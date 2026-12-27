---
name: deploy-prod
description: >-
  Deploy OpenMMO to production, transfer scoped public village changes while
  preserving production player data, verify services and world data, and publish
  agent-client / openmmo-mcp releases when required. Use when the user asks to
  deploy, ship, or push to prod.
---

# Deploy OpenMMO to Production

Follow the shared deployment runbook in [deploy.md](../../../.claude/commands/deploy.md)
and the public village transfer procedure in [deploy-prod/SKILL.md](../../../.codex/skills/deploy-prod/SKILL.md#public-village-transfers).

## Checklist

1. **Preflight**
   - Read `~/work/notes/DEPLOY_NOTES.md` first and honor all pending transfers and production data preservation rules.
   - Check `git status -sb`, `git fetch origin master`, and the commits since `prod`'s currently deployed commit (including any planned `agent-client` / `openmmo-mcp` version bump), then **draft the bilingual announcement (`data/announcements/YYYY-MM-DD-*.md`) and get explicit user approval first** — before running `git push`, `pre-push-check.sh`, version-bump commits, release packaging, or village staging. Apply any user edits before continuing (or confirm upfront if a pure internal change needs no announcement).
   - Run `bash tools/check-assets.sh`; if any assets in `client/public/` or `assets/` are unpinned or modified, run `bash tools/push-assets.sh` and commit `assets.lock`.
   - Commit and push any unpushed or deployment commits (such as `assets.lock` or crate version bumps) to `origin/master`, following the shared runbook's pre-push checks (redirect background output to a file), and verify that local `master` matches `origin/master`.
   - Diff `data/banned_names.txt` against `prod`; merge any prod-only edits locally before copying up, or skip if identical.
   - Inventory public village changes (buildings, `objects/`, terrain `height`/`grass`/`trees`/`landscaping`/`splat`, NPC `config.toml`) against prod's actual baseline, stage patches against prod originals, and numerically verify floor clearance, grass/tree removal, placement bounds, and outside-scope preservation.
2. **Deploy**
   - Prepare a versioned record directory under `~/work/notes/openmmo-YYYYMMDD-vNNN/` and on `prod` under `/home/ubuntu/deploy-YYYYMMDD-vNNN/`.
   - Back up prod binaries, webroot, dashboard, and patched files before changes; hook service stop, SQLite DB backup + integrity check, and atomic village patch + targeted `terrain-manifests` refresh right before `# Publish only after every required build succeeds.`.
   - Launch detached via `setsid nohup` and monitor until `==> deployed <commit>`.
3. **Verify & Release**
   - Check `systemctl is-active openmmo-server openmmo-agent-client` and `journalctl` startup/error logs.
   - Verify public terrain manifests/bytes and transferred objects/housing/NPCs; note any pending in-game visual checks.
   - If `PROTOCOL_VERSION` or `agent-client/` / `openmmo-mcp/` changed, tag and publish `agent-client-vX.Y.0` (Linux tarball + Windows zip via `pc4090` pwsh 7) and `openmmo-mcp-vM.N.P` (bare binaries + `.mcpb`, `--latest=false`).
   - Update `~/work/notes/DEPLOY_NOTES.md` (and clean up stale completed notes if 2+ days since last cleanup).
