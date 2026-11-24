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

	/// UCI_ShowWDL: win / draw / loss per mille for an internal score, from the WDL fit of the iter 1-4 data
	/// (Stockfish's model: a and b cubic in material / 58, material = pawns 1, minors 3, rooks 5, queens 9)
	pub fn to_wdl(score: ScoreType, material: i32) -> (i32, i32, i32) {
		if score >= Self::MATE_IN_MAX {
			return (1000, 0, 0);
		}
		if score <= -Self::MATE_IN_MAX {
			return (0, 0, 1000);
		}
		const AS: [f64; 4] = [-677.242, 1962.493, -1954.987, 866.572];
		const BS: [f64; 4] = [-144.067, 308.239, -139.487, 164.280];
		let m = material.clamp(17, 78) as f64 / 58.0;
		let a = ((AS[0] * m + AS[1]) * m + AS[2]) * m + AS[3];
		let b = ((BS[0] * m + BS[1]) * m + BS[2]) * m + BS[3];
		let v = score as f64;
		let w = (1000.0 / (1.0 + ((a - v) / b).exp())).round() as i32;
		let l = (1000.0 / (1.0 + ((a + v) / b).exp())).round() as i32;
		(w, 1000 - w - l, l)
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
