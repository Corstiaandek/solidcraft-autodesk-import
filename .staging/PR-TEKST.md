# Upstream PR text (English)

Unsolicited contribution — please feel free to decline or reshape.

## Summary

Improves Inventor sheet-metal import, mid-history recovery, and large-assembly budgets so more features stay editable without aborting the import:

1. **Body restore after unsupported features** — when a `feature-kind` / `feature-error` would leave the rebuild with no body, insert the solid as it was just after that feature so later holes, extrude-cuts and fillets can still become living features instead of failing with “no body”.
2. **Sheet metal** — map Definition / Plate·Face / Bend / Corner / Flange toward `sheet.recognize` (preferred, with thickness and bend radius from the Definition when known) or a contour/base flange from the base sketch. Design files use SolidCraft 0.53 timeline types (`sheet_recognize`, `sheet_base`, `sheet_contour`, `sheet_flange`, `sheet_corner_join`) and store rules under `sheet` / `sheet.manage_rules` (not a `sheet_rule` feature). Deviations go through the existing loss system.
3. **Sketches on the body** — when a history face pick is missing, place the sketch on a coplanar face of the stored/restored solid so projections can still resolve.
4. **Configurable import budget** — fuel / memory / deadline (defaults 1×10¹¹ / 128 MiB / 600 s), assembly check time (`check_ms` / `check_rounds`), and `history_fuel_share` (default 0.2) via plugin options and `runtime.limits`. Plugin logs are summarised so the host 1 KiB / 64 KiB log limit is not exceeded. When the history fuel share is spent, remaining parts keep exact solids (`part-history-over-budget`) and the assembly import still finishes.

### Local checks (generic)

- Folded sheet-metal part (history): most features live through `sheet.recognize`, with holes and a cut; sketches mostly on their face; volume difference well under 0.1 %. One cut across a bend does not come over. Bend/Corner/corner rounds are absorbed into the recognized sheet body. In checked mode the file may stay exact geometry when the rebuild differs.
- Second sheet-metal part: most features carried; small volume difference. Non-sheet control part unchanged (full feature history).
- Large multi-hundred-part assembly: completes within raised fuel/time; no parts dropped from the design; part histories still largely fall back to exact solids (see known limits).

## Known limits

- A **cut across a bend** is not reconstructed as a living feature after recognize.
- **Bend / Corner / corner rounds** are absorbed into the recognized sheet body rather than kept as separate editable features (unless covering/covered edge names allow `sheet.corner_join`).
- **Assembly part histories** often stay as exact solids: `part-history-combined`, `part-history-lost-features`, `part-history-differs` (pre-existing gates), plus `part-history-over-budget` when the shared history fuel/time slice is spent. Raising budgets finishes the import; it does not by itself keep every part’s history.

## Test plan

- `cargo test --workspace --locked`
- `cargo clippy --workspace --locked -- -D warnings` (host)
- `cargo clippy --target wasm32-unknown-unknown -p inventor-plugin --locked -- -D warnings`
- Unit tests for sheet timeline types vs SolidCraft 0.53, sheet command emission, host log budget, and history-fuel-share fallback

No company part numbers or proprietary dimensions are included; fixtures are synthetic or existing upstream samples.
