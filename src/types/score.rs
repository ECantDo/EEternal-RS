use crate::types::MAX_PLY;

pub type ScoreType = i32;
pub struct Score;

impl Score {
	pub const ZERO: ScoreType = 0;
	pub const NONE: ScoreType = 32002;
	pub const INF: ScoreType = 32001;
	pub const MATE: ScoreType = 32000;

	pub const MATE_IN_MAX: ScoreType = Self::MATE - MAX_PLY as ScoreType;

	pub const fn mated_in(ply: i32) -> ScoreType {
		(ply as ScoreType) - Self::MATE
	}

	// Internal eval at which the WDL fit (iter 1-4 data, 58 material) gives a 50% win; UCI output shows that as +100
	pub const NORMALIZE_TO_PAWN: ScoreType = 197;

	pub fn to_display_cp(score: ScoreType) -> ScoreType {
		(score * 100 + score.signum() * Self::NORMALIZE_TO_PAWN / 2) / Self::NORMALIZE_TO_PAWN
	}

	pub fn score_to_mate_moves(score: ScoreType) -> ScoreType {
		let dst: ScoreType = Self::MATE - score.abs();
		let moves: ScoreType = (dst + 1) / 2;
		if score > 0 { moves } else { -moves }
	}
}

pub const fn is_valid(score: ScoreType) -> bool {
	score != Score::NONE
}
