### Assemblies

- When Dutchman checks a Fusion design's stored positions against its joints, it reads a joint to a part
  inside a component where that part is. Before, such a joint could make it turn down right positions.
- A joint to a part inside a component that is placed more than once is converted for the later copies
  too.
- When a joint names a part that isn't written, such as one whose linked file is missing, and Dutchman
  finds where the design has it, the joint holds the component around it there, and the report says so.
