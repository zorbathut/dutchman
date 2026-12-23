# Native body operands

Extrude Boolean targets bind to the feature's exact stored input evaluation.
Resolved body identities, including native targets wrapping a resolved body,
are accepted when that state holds the body. Resolved faces and edges bind
through their unique owning body. Face and edge witnesses use the same input
geometry resolvers as extent faces and blends. A witness alone does not name
a whole body. A pick that lies in a sketch is part of that sketch, so its witness
never selects a body face or edge. Instance and domain selections remain unsupported.

Lofts, helical sweeps, coils, and solid primitives resolve their Boolean targets the same way, and so
does a sweep whose own reader does not take the list. When the list names only some of the
input bodies, the projected row keeps it as `targets`: a `historical` selection of the input
state and its bodies. A list of every input body is left out of the row.

Combine also supports pinned earlier states and bodies named by an earlier
feature's unique stored result. Existing plain body operands retain their
previous conversion behavior. Bodies present only later, or never present in
an applicable earlier evaluation, cannot establish an input operand.

For diagnostics on a build machine, run `bash lanejob/probe.sh FILE...` to build
the small example and write `.lane/out/probe.counts.txt`. It selects features
from actual projection refusal rows, then prints target enums, witness presence,
resolved counts, input evaluation membership, and creator ordinals. Ordinals in
the diagnostic refer to the design feature array (zero based). No geometry or
native token text is printed. `bash lanejob/m.sh FILE...` prints projection mode,
mapped/blocked counts and the first refusal. These are core projection counts;
SolidCraft writer validation remains a separate CI check.
