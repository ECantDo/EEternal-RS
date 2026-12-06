use crate::types::MAX_PLY;

pub type ScoreType = i32;
pub struct Score;

impl Score {
	pub const ZERO: ScoreType = 0;
	pub const NONE: ScoreType = 32002;
	pub const INF: ScoreType = 32001;
	pub const MATE: ScoreType = 32000;

	pub const MATE_IN_MAX: ScoreType = Self::MATE - MAX_PLY as ScoreType;
	/// Syzygy tablebase win (`tablebase::tb_score`: TB_WIN - ply): below every mate, above every evaluation
	pub const TB_WIN: ScoreType = Self::MATE_IN_MAX - 1;
	pub const TB_WIN_IN_MAX: ScoreType = Self::TB_WIN - MAX_PLY as ScoreType;

	pub const fn mated_in(ply: i32) -> ScoreType {
		(ply as ScoreType) - Self::MATE
	}

	/// The WDL fit of the iter 1-4 data (Stockfish's model): a(m) is the internal score with a 50% win chance and b(m)
	/// the curve's width, both cubic in material / 58 (pawns 1, minors 3, rooks 5, queens 9; clamped 17..78)
	fn wdl_params(material: i32) -> (f64, f64) {
		const AS: [f64; 4] = [-677.242, 1962.493, -1954.987, 866.572];
		const BS: [f64; 4] = [-144.067, 308.239, -139.487, 164.280];
		let m = material.clamp(17, 78) as f64 / 58.0;
		let a = ((AS[0] * m + AS[1]) * m + AS[2]) * m + AS[3];
		let b = ((BS[0] * m + BS[1]) * m + BS[2]) * m + BS[3];
		(a, b)
	}

	/// UCI score: +100 = a 50% win chance at this material (like Stockfish's and Reckless's to_cp)
	pub fn to_display_cp(score: ScoreType, material: i32) -> ScoreType {
		let (a, _) = Self::wdl_params(material);
		(100.0 * score as f64 / a).round() as ScoreType
	}

	/// UCI_ShowWDL: win / draw / loss per mille for an internal score
	pub fn to_wdl(score: ScoreType, material: i32) -> (i32, i32, i32) {
		if score >= Self::TB_WIN_IN_MAX {
			return (1000, 0, 0);
		}
		if score <= -Self::TB_WIN_IN_MAX {
			return (0, 0, 1000);
		}
		let (a, b) = Self::wdl_params(material);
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
