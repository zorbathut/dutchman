# Synthetic repros for dutchman-cad/dutchman#1519

These files are CC0. Each was built through the Fusion API in a new, empty design, with no third-party content, never saved to the cloud, and exported locally as a Fusion archive. Each `.json` file is the builder's readback: the timeline, the bodies, the volume and the build times.

## validator-slowdown/

**What it shows:** cadmpeg `faec7e64a3` ("freecad: resolve legacy picks in Body member states") makes Fusion files with many features much slower to convert, and `87ea05efc4` makes them slower still. Both change `crates/cadmpeg-ir/src/validate/topology.rs`. For each model feature, `check_feature_references` now loops over every design evaluation, and inside that loop it searches `design.features` and `model.features` and can resolve the evaluation's state.

**The designs:** each is one 10 mm block plus N bosses. Each boss is its own sketch (a 4 mm circle) with a 3 mm Join extrude, so the timeline has about 2N items.

**Timings:** wall time of `dutchman convert --no-verify` (Dutchman `b5c87f583`, with only the cadmpeg pin changed), on one ilmarinen worker, one file at a time. Every pin rebuilds every feature (302, 602 and 1,202).

| File | Timeline items | `8460f16016` (old pin) | `3e40af2c34` (parent) | `faec7e64a3` | `87ea05efc4` |
|---|---|---|---|---|---|
| big_150.f3d | 302 | 2 s | 2 s | 8 s | 8 s |
| big_300.f3d | 602 | 10 s | 10 s | 38 s | 43 s |
| big_600.f3d | 1,202 | 46 s | 42 s | 242 s | 292 s |

In the corpus, the real designs that time out after the pin move go from about 20 s to 515–785 s. Their bodies have much more topology per state than these bosses do.

## Multi-part archive class (no synthetic repro yet)

None of the synthetic designs reproduces the drop to 0 features. Five tries: three parametric multi-component designs and two direct-modeling designs. This is the mechanism, read from the reports of the affected corpus files:

- **The affected designs:** Fusion Electronics board models. Their timeline holds a few items, and many sketches belong to no timeline item ("the scope tail of sketch owner … stores no state of a timeline item").
- **Before the pin move:** cadmpeg gave each such sketch an owner at the start of the history (`f3d/history.sketch-owner-assumed`), and Dutchman projected the design layer (`design-history/projected`).
- **After `6bb5238959`:** these owners go into an unordered `f3d:design:container#sketches` group, as cadmpeg's test `unlisted_owners_precede_timeline_items_or_stay_in_a_root_group` describes.
- **Where the history is lost:** Dutchman's projector (`crates/dutchman-core/src/design_history/timeline.rs`) accepts only timeline containers. It refuses the whole design: "the container f3d:design:container#sketches is not a timeline, and only timelines are projected". Every sketch is lost (`design-history/not-projected`).
