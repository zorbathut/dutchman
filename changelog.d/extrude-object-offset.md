### History

- Extrudes that end at an offset from a flat face now come out at the right length, with a
  positive offset ending farther along the extrude, whichever way the face looks. At a slanted
  face, an offset along the extrude direction was too long or too short before.
- An offset from a curved end face is kept only when the result matches the original body, and an
  offset that leaves the extrude no length stops with a reason that names the offset.
