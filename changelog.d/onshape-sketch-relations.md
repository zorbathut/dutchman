### History

- Keep sketch offsets, sketch patterns (circular and linear), and distances to circle edges as live
  SolidCraft constraints where the solved sketch shows them. Distances to circle edges and
  concentric offsets need SolidCraft 0.69.0 or newer.
- Keep symmetric points, lines, circles, and arcs mirrored about a sketch line, a sketch axis,
  or a default plane, where the solved sketch shows the mirror.
- Tie circles concentric with the Origin, and points level with it, to the Origin point.
- Name every sketch relation that reaches another sketch, a construction plane, or model
  geometry in the report, instead of losing some of them without a note.
- Draw FreeCAD sketches without their pattern and circle distance constraints, with a note,
  instead of refusing the sketch.
