#![cfg_attr(feature = "nightly", feature(hint_prefetch))]
pub mod attacking;
pub mod board;
pub mod history;
pub mod nnue;
pub mod nnue_threats;
pub mod params;
pub mod platform;
pub mod rays;
pub mod search;
#[cfg(feature = "data_gen")]
pub mod self_play;
pub mod settings;
pub mod tablebase;
pub mod threads;
pub mod time_manager;
pub mod types;
pub mod uci;
pub mod utils;

pub fn initialize() {
	attacking::initialize_lookups();
	#[cfg(feature = "embed-nnue")]
	if nnue::try_init_embedded() {
		crate::outln!(
			"Loaded embedded NNUE networks, using the {} one",
			nnue::active_net().name()
		);
	} else {
		crate::outln!("No NNUE network found, using classical evaluation");
	}

	// Init search stuff
	search::search_types::LMR_TABLE[0][0];
}
