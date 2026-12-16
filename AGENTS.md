# Skyshot (Archipelago Fork)

## Agent skills

### Issue tracker

Issues live in GitHub Issues (`anuragdeshpande/skyshot`) and are managed with `gh`. See `docs/agents/issue-tracker.md`.

### Triage labels

Use the canonical triage labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, and `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout (`GLOSSARY.md` and `docs/adr/` at repo root). See `docs/agents/domain.md`.

## Fork & Upstream Rules

- **License**: `GPL-3.0-or-later` (`LICENSE`). Keep all modifications open source and preserve upstream notices.
- **Remotes**: `origin` is `anuragdeshpande/skyshot`; `upstream` is `zoranmod/skyshot` (read-only).
- **Platform parity**: Follow `docs/MAC-PORT.md` and `docs/FEATURES.md` so shared `src/ui/` changes keep both Windows and macOS building cleanly.
