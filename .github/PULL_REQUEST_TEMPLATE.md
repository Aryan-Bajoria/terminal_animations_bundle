## Summary
Describe what this PR adds or fixes.

## Checklist
- [ ] Zero third-party runtime dependencies added (Python 3.10+ stdlib only)
- [ ] Zero `▀` half-block bitmaps and native transparent background (`bg=None` on ≥95% of cells)
- [ ] Tested on both `80×24` and `110×36` terminals (and with `NO_COLOR=1` if applicable)
- [ ] Ran `python3 scripts/verify_bundles.py` and all checks pass
- [ ] Updated relevant `README.md` / `CHANGELOG.md` entries if user-facing behavior changed
