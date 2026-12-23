mod assembly;
mod cc0_partial_measure;
#[path = "../common/mod.rs"]
mod common;
mod compare_kernel;
mod drawing;
mod drawing_rotation;
mod end_to_end;
mod helpers;
mod history;
mod kept_steps;
mod only_body;
mod onshape;
mod openscad;
mod parts_package;
mod preflight;
mod robustness;
mod several_profiles;
mod stored_states;
#[path = "../../../dutchman/tests/support/phase.rs"]
mod test_phase;
mod topological_edges;

use test_phase::{exclusive_test, parallel_test};
