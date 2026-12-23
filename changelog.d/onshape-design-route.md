### Formats

- Read Onshape Part Studio history through cadmpeg's shared design layer, and fall back to
  Dutchman's earlier reader with a named reason when cadmpeg refuses a bundle or reads its
  rollback states only in part. See docs/onshape.md.
- Onshape thin-wall extrudes convert on SolidCraft 0.44 or newer only when cadmpeg reads the
  bundle and the extrude names no target body. Thin-wall extrudes that name the body they join,
  cut, or intersect, and all thin-wall extrudes in a bundle the earlier reader handles, keep
  the final geometry with the reason.
