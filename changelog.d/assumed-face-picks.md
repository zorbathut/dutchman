### History

- Extrude, Delete Face, and Move Face steps whose picked face the reader had to assume are now
  rebuilt when the shapes stored right before and after the step confirm that face.
- When those shapes point to another face, fit several faces, or don't show the face, the step
  is still not rebuilt, and the report now says which.
