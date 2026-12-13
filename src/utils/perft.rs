use crate::board::{Board, generate_moves::*};
use crate::board::make_move::{DontUpdateThreats, UpdateThreats};
use crate::platform::Instant;

struct PerftInputs {
	fen: &'static str,
	expected_results: &'static [u64],
	depth: u8,
}

const PERFT_TESTS: &[PerftInputs] = &[
	PerftInputs {
		fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
		expected_results: &[1, 20, 400, 8902, 197281, 4865609, 119060324],
		depth: 5,
	},
	PerftInputs {
		fen: "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - ",
		expected_results: &[1, 48, 2039, 97862, 4085603, 193690690, 8031647685],
		depth: 4,
	},
	PerftInputs {
		fen: "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1 ",
		expected_results: &[
			1, 14, 191, 2812, 43238, 674624, 11030083, 178633661, 3009794393,
		],
		depth: 6,
	},
	PerftInputs {
		fen: "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
		expected_results: &[1, 6, 264, 9467, 422333, 15833292, 706045033, 27209691363],
		depth: 5,
	},
	PerftInputs {
		fen: "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
		expected_results: &[1, 44, 1486, 62379, 2103487, 89941194],
		depth: 4,
	},
	PerftInputs {
		fen: "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
		expected_results: &[
			1,
			46,
			2079,
			89890,
			3894594,
			164075551,
			6923051137,
			287188994746,
			11923589843526,
			490154852788714,
		],
		depth: 4,
	},
];

impl Board {
	pub fn perft_bulk(&mut self, depth: usize) -> u64 {
		if depth == 0 {
			return 1;
		}

		let ml = self.generate_all_legal_moves::<AllMoves>();

		if depth == 1 {
			return ml.len() as u64;
		}

		let mut nodes = 0;
		for move_entry in &ml {
			self.make_move::<UpdateThreats>(move_entry.mv());
			nodes += self.perft_bulk(depth - 1);
			self.undo_move(move_entry.mv());
		}
		nodes
	}
	pub fn perft(&mut self, depth: usize) -> u64 {
		if depth == 0 {
			return 1;
		}

		let ml = self.generate_all_legal_moves::<AllMoves>();

		let mut nodes = 0;
		for move_entry in &ml {
			self.make_move::<UpdateThreats>(move_entry.mv());
			nodes += self.perft(depth - 1);
			self.undo_move(move_entry.mv());
		}
		nodes
	}
}

pub fn perft_test() {
	crate::outln!("=====> Running full perft test");
	let test_start = Instant::now();
	let mut total: u64 = 0;
	for test in PERFT_TESTS.iter().chain(PERFT_960_TESTS) {
		let mut board = Board::parse_fen_string(test.fen).unwrap();
		let perft_start = Instant::now();
		let result = board.perft(test.depth as usize);
		let duration = perft_start.elapsed().as_millis();
		total += result;
		let nps = (result as u128) * 1000 / duration;
		let success = if result == test.expected_results[test.depth as usize] {
			"[PASS]"
		} else {
			&*format!("[FAIL] {}", test.expected_results[test.depth as usize])
		};
		crate::outln!(
			"Result: {} \t Depth: {} \t Time: {:?} ms \t nps: {} \t {}",
			result,
			test.depth,
			duration,
			nps,
			success
		);
	}
	let duration = test_start.elapsed().as_millis();
	let nps = (total as u128) * 1000 / duration;
	crate::outln!("Total Time: {:?} ms\nTotal nps: {}", duration, nps);
}

/// Chess960 positions (Shredder-FEN castling) from Stockfish's perft with UCI_Chess960, cross-checked against
/// python-chess (ChessTester/Chess960/perft960_gen.py makes this table). Start positions, DFRC (white and black from
/// different start positions), and castling edge cases: king that doesn't move, king landing on its rook's square,
/// a rook that was shielding the king's destination, king castling toward the rook.
const PERFT_960_TESTS: &[PerftInputs] = &[
	// start #0
	PerftInputs {
		fen: "bbqnnrkr/pppppppp/8/8/8/8/PPPPPPPP/BBQNNRKR w HFhf - 0 1",
		expected_results: &[1, 20, 400, 9006, 201143, 4975808],
		depth: 4,
	},
	// start #518
	PerftInputs {
		fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w HAha - 0 1",
		expected_results: &[1, 20, 400, 8902, 197281, 4865609],
		depth: 4,
	},
	// start #959
	PerftInputs {
		fen: "rkrnnqbb/pppppppp/8/8/8/8/PPPPPPPP/RKRNNQBB w CAca - 0 1",
		expected_results: &[1, 20, 400, 9006, 201143, 4973573],
		depth: 4,
	},
	// start #77
	PerftInputs {
		fen: "nnrbkqbr/pppppppp/8/8/8/8/PPPPPPPP/NNRBKQBR w HChc - 0 1",
		expected_results: &[1, 19, 361, 7710, 163799, 3930411],
		depth: 4,
	},
	// start #333
	PerftInputs {
		fen: "nrqbkrbn/pppppppp/8/8/8/8/PPPPPPPP/NRQBKRBN w FBfb - 0 1",
		expected_results: &[1, 18, 324, 6656, 136027, 3156277],
		depth: 4,
	},
	// start #700
	PerftInputs {
		fen: "rbqknnbr/pppppppp/8/8/8/8/PPPPPPPP/RBQKNNBR w HAha - 0 1",
		expected_results: &[1, 20, 400, 8990, 201166, 4986684],
		depth: 4,
	},
	// start #878
	PerftInputs {
		fen: "qrkrnbbn/pppppppp/8/8/8/8/PPPPPPPP/QRKRNBBN w DBdb - 0 1",
		expected_results: &[1, 19, 361, 7746, 165423, 3936044],
		depth: 4,
	},
	// DFRC #123/#456
	PerftInputs {
		fen: "rbnnbkqr/pppppppp/8/8/8/8/PPPPPPPP/NQRNBKRB w GCha - 0 1",
		expected_results: &[1, 20, 400, 8936, 199179, 4908762],
		depth: 4,
	},
	// DFRC #900/#12
	PerftInputs {
		fen: "qbnnrkbr/pppppppp/8/8/8/8/PPPPPPPP/RBBKQRNN w FAhe - 0 1",
		expected_results: &[1, 19, 380, 8118, 180643, 4326468],
		depth: 4,
	},
	// king stays put
	PerftInputs {
		fen: "1r4kr/pppppppp/8/8/8/8/PPPPPPPP/1R4KR w HBhb - 0 1",
		expected_results: &[1, 24, 576, 13518, 317204, 7340371],
		depth: 4,
	},
	// king onto rook square
	PerftInputs {
		fen: "rr3k2/8/8/8/8/8/8/RR3KR1 w GBb - 0 1",
		expected_results: &[1, 31, 535, 16610, 352889, 11158553],
		depth: 4,
	},
	// rook was the shield
	PerftInputs {
		fen: "4k3/8/8/8/8/8/8/rR1K3R w HB - 0 1",
		expected_results: &[1, 18, 201, 4683, 67994, 1720584],
		depth: 4,
	},
	// king moves right
	PerftInputs {
		fen: "r1k4r/8/8/8/8/8/8/RK5R w HAha - 0 1",
		expected_results: &[1, 24, 498, 11516, 257253, 6079361],
		depth: 4,
	},
	// queenside, king stays
	PerftInputs {
		fen: "r1k4r/8/8/8/8/8/8/R1K4R w HAha - 0 1",
		expected_results: &[1, 26, 570, 13776, 313736, 7571396],
		depth: 4,
	},
	// rooks beside king
	PerftInputs {
		fen: "3rkr2/pppppppp/8/8/8/8/PPPPPPPP/3RKR2 w FDfd - 0 1",
		expected_results: &[1, 23, 529, 12012, 272716, 6150251],
		depth: 4,
	},
	// midgame
	PerftInputs {
		fen: "1rqbkrbn/1ppppp1p/1n6/p1N3p1/8/2P4P/PP1PPPP1/1RQBKRBN w FBfb - 0 9",
		expected_results: &[1, 29, 502, 14569, 287739, 8652810],
		depth: 4,
	},
	// midgame 2
	PerftInputs {
		fen: "rbbqn1kr/pp2p1pp/6n1/2pp1p2/2P4P/P7/BP1PPPP1/R1BQNNKR w HAha - 0 9",
		expected_results: &[1, 27, 916, 25798, 890435, 26302461],
		depth: 4,
	},
];

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn perft_960() {
		for test in PERFT_960_TESTS {
			let mut board = Board::parse_fen_string(test.fen).unwrap();
			for depth in 1..=test.depth as usize {
				assert_eq!(
					board.perft_bulk(depth),
					test.expected_results[depth],
					"{} at depth {depth}",
					test.fen
				);
			}
		}
	}
}
