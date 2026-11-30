# Datagen iterations

What each round of NNUE training data (an *iteration*) is: how it was played, by which engine, and what it was used for. Written by `iteration_docs.py` in the datagen repo from `server-pipeline/iterations.json` (notes) and the server's upload ledger (counts); the lab site shows the same thing live at `/datagen/iterations`.
Who played the games: [contributors.md](contributors.md).

## How the data is made

- **Format:** [viriformat](https://github.com/cosmobobak/viriformat) game records: a start position, then every move with the side-to-move engine's search score (white-relative, EEternal's internal units) and the game result. Training (bullet) turns each move into a position labelled with that score and the result (WDL blend).
- **Fixed nodes:** every move is a search of a fixed node count (5k for most iterations, 25k for iteration 3), so the data doesn't depend on how fast a helper's CPU is.
- **Openings:** a few random plies from the start position (or DFRC starts, or a book of positions), thrown away if a quick search says one side is already winning, so games start balanced but varied.
- **Self-play:** EEternal plays itself (`datagen` command, `src/self_play.rs`). Since 165a8e3 (2026-10-24): mates are adjudicated when both searches see one, wins at 1500 cp for 4 plies, and moves before game ply 16 are searched at nodes/10 (they aren't training positions anyway).
- **Adversarial:** self-play where one side uses the big (1024) net and the other the small (512) net.
- **vs engine:** EEternal against another engine over UCI (the datagen client, then `vs_driver`). Only EEternal's own moves are training positions; the opponent's moves carry the sentinel score 32767 and the trainer drops them, so a vs-engine file holds about half as many usable positions as its move count. Games are played to mate or a draw both engines agree on. The opponent's nodes are set so EEternal scores well under 50%: a stronger opponent shows where EEternal's evaluation is wrong.
- **Filtering:** viriformat's default filter drops positions before ply 16, with under 4 pieces, in check, where the move played is a capture or promotion, or with |score| > 31339 (which drops the vs-engine sentinel). That keeps about 65% of self-play positions; SKIP=0.5 then has the trainer use a random half.

## Summary

| # | Kind | Dates | Engine nodes | Opponent | EEternal score | Positions | Games | CPU time |
|---|---|---|---|---|---|---|---|---|
| 1 | self-play | 2026-10-18 | 5,000 |  |  | 262.0M | 2.2M | 326 h |
| 2 | self-play | 2026-10-18 to 2026-10-20 | 5,000 |  |  | 4.35B | 37.4M | 4,799 h |
| 3 | adversarial | 2026-10-23 to 2026-10-31 | 25,000 |  |  | 1.50B | 14.5M | 8,955 h |
| 4 | self-play (DFRC) | 2026-10-31 | 5,000 |  |  | 601.0M | 6.0M | 742 h |
| 5 | vs engine | 2026-11-27 to 2026-11-28 | 5,000 | Stockfish 15 (CCRL ~3740) @ 3,000 | 44.7% | 50.3M | 813k | 142 h |
| 6 | vs engine | 2026-11-28 | 2,400 | Stockfish 12 (CCRL ~3655) @ 5,000 |  | 247k | 4k | 1 h |
| 7 | vs engine | 2026-11-28 | 2,000 | Stockfish 11 (CCRL ~3563) @ 7,300 | 40.4% | 50.4M | 970k | 139 h |
| 8 | vs engine | 2026-11-28 | 2,000 | Reckless 0.7.0 (CCRL ~3492) @ 5,900 | 33.4% | 50.4M | 899k | 118 h |
| 9 | vs engine | 2026-11-28 | 4,000 | Stockfish 12 (CCRL ~3655) @ 5,000 | 67.4% | 50.3M | 866k | 154 h |
| 10 | self-play | 2026-11-30 | 5,000 |  |  | 65.1M | 607k | 58 h |
| 100 | subset | |  |  | | | | |
| 11 | vs engine | 2026-11-30 | 5,000 | Stockfish 19 @ 5,000 | 9.6% | 801k | 14k | 4 h |
| 12 | vs engine | 2026-11-30 | 5,000 | Stockfish 19 @ 1,500 | 46.0% | 64.2M | 933k | 140 h |
| 13 | vs engine | 2026-11-30 | 5,000 | Stockfish 19 @ 1,550 | 44.5% | 64.3M | 934k | 142 h |
| 14 | vs engine | 2026-11-30 | 5,000 | Stockfish 19 @ 1,550 | 44.4% | 45.6M | 663k | 101 h |
| 15 | vs engine (book) (collecting) | 2026-11-30 | 5,000 | Stockfish 19 @ 1,550 | 43.8% | 12.8M | 215k | 30 h |

Positions = moves stored (vs-engine: EEternal's moves only). CPU time = the clients' measured thread time.

## Iteration 1: First self-play data

| | |
|---|---|
| Kind | self-play |
| Collected | 2026-10-18 to 2026-10-18: 262,028,257 positions, 2,166,013 games, 326 CPU hours, 2 accounts |
| Engine | V0.2.3 with the self-play datagen code (committed as 614887e) |
| Net | 0.2.3's embedded net |
| Nodes per move | 5,000 |
| Openings | startpos + 8-10 random plies |
| Rules | old rules: wins adjudicated at 2000 cp for 6 plies, every move searched at full nodes |

Only my own machines. Trained the first bullet nets: 128 hidden, then horizontal mirroring and output buckets.

Used for: V0.2.4 net (mirrored); V0.2.5 net (8 output buckets).

## Iteration 2: Mass 5k self-play

| | |
|---|---|
| Kind | self-play |
| Collected | 2026-10-18 to 2026-10-20: 4,350,006,302 positions, 37,351,765 games, 4,799 CPU hours, 9 accounts |
| Engine | V0.2.5 (d203d9f, the iteration-1 net); from 2026-10-20 00:42 f622d07 (search state reused between games, faster) |
| Net | iteration-1 net (768hm-128x2-1-ob8) |
| Nodes per move | 5,000 |
| Openings | startpos + 8-10 random plies |
| Rules | old rules (as iteration 1) |

The first iteration with helpers; Mr_Nano alone played over half of it. Still the biggest dataset (4.35B positions).

Used for: V0.2.6 dual nets (512 small + 1024 big, 4 king buckets), trained on iterations 1+2.

## Iteration 3: 25k big-vs-small net games

| | |
|---|---|
| Kind | adversarial |
| Collected | 2026-10-23 to 2026-10-31: 1,500,264,098 positions, 14,496,330 games, 8,955 CPU hours, 10 accounts |
| Engine | c04e2e2 (adversarial mode: one side uses the 1024 big net, the other the 512 small net); from 2026-10-24 165a8e3 (new datagen rules) |
| Net | the V0.2.6 / 0.3.0 dual nets |
| Nodes per move | 25,000 |
| Openings | startpos + 8-10 random plies, then 8-14 from 165a8e3 |
| Rules | from 165a8e3: mates adjudicated once both searches report one, wins at 1500 cp for 4 plies, moves before game ply 16 searched at nodes/10 |

High-quality, deep-search data (5x the nodes of the others). Costliest iteration by far (~9,000 CPU hours). Fine-tunes use this iteration alone.

Used for: 0.3.x nets (iterations 1-4 merged); fine-tunes (iteration 3 only).

## Iteration 4: Double Fischer random openings

| | |
|---|---|
| Kind | self-play (DFRC) |
| Collected | 2026-10-31 to 2026-10-31: 601,016,648 positions, 5,977,004 games, 742 CPU hours, 9 accounts |
| Engine | bf592d1 (master, Chess960 support) |
| Nodes per move | 5,000 |
| Openings | DFRC (double Fischer random) start positions + random plies |
| Rules | 165a8e3 rules |

Unusual piece placements, to make the net more general (and for Chess960 play).

Used for: 0.3.x nets (iterations 1-4 merged).

## Iteration 5: vs Stockfish 15

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-27 to 2026-11-28: 50,255,214 positions, 813,004 games, 142 CPU hours, 3 accounts |
| Engine | e3d2dfb |
| Nodes per move | 5,000 |
| Opponent | Stockfish 15 (CCRL ~3740) at 3,000 nodes |
| EEternal's results | +271,843 =182,611 -358,550 (44.7% over 813,004 games) |
| Openings | startpos + 8-14 random plies, kept if EEternal's 10k-node search is within +-500 |

The first data against another engine. The opponent gets fewer nodes so EEternal scores 35-50%: a stronger opponent punishes its mistakes. Only EEternal's own moves are training positions (the opponent's carry the 32767 sentinel and are dropped). Games played to mate (no eval adjudication). Played by the client's Python loop.

Used for: vs experiment arm B45 (64-hidden net, +25.8 vs self-play A1); vs512 runs (iterations 1-9).

## Iteration 6: vs Stockfish 12 (aborted)

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-28 to 2026-11-28: 246,913 positions, 4,310 games, 1 CPU hours, 2 accounts |
| Engine | e3d2dfb |
| Nodes per move | 2,400 |
| Opponent | Stockfish 12 (CCRL ~3655) at 5,000 nodes |

Ended almost at once by a queue bug (auto-start and a script's Start now both fired). Not used; SF12 ran again as iteration 9.

## Iteration 7: vs Stockfish 11

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-28 to 2026-11-28: 50,432,057 positions, 970,466 games, 139 CPU hours, 3 accounts |
| Engine | e3d2dfb |
| Nodes per move | 2,000 |
| Opponent | Stockfish 11 (CCRL ~3563) at 7,300 nodes |
| EEternal's results | +345,650 =93,542 -531,274 (40.4% over 970,466 games) |
| Openings | as iteration 5 |

Nodes calibrated by lab match 0426 for EEternal ~37%.

Used for: vs experiment arm B40 (+18.8 vs A1); vs512 runs.

## Iteration 8: vs Reckless 0.7.0

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-28 to 2026-11-28: 50,415,810 positions, 899,381 games, 118 CPU hours, 3 accounts |
| Engine | e3d2dfb |
| Nodes per move | 2,000 |
| Opponent | Reckless 0.7.0 (CCRL ~3492) at 5,900 nodes |
| EEternal's results | +237,741 =125,500 -536,140 (33.4% over 899,381 games) |
| Openings | as iteration 5 |

A non-Stockfish opponent with a different style. Calibrated by lab match 0430.

Used for: vs experiment arm B33 (+19.4 vs A1); vs512 runs.

## Iteration 9: vs Stockfish 12

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-28 to 2026-11-28: 50,284,613 positions, 865,959 games, 154 CPU hours, 3 accounts |
| Engine | e3d2dfb |
| Nodes per move | 4,000 |
| Opponent | Stockfish 12 (CCRL ~3655) at 5,000 nodes |
| EEternal's results | +502,729 =161,425 -201,805 (67.4% over 865,959 games) |
| Openings | as iteration 5 |

EEternal set to 4k (not the calibrated 2.4k), so it won most games: the 'too easy' end of the experiment.

Used for: vs experiment arm B67 (+6.4 vs A1); vs512 runs.

## Iteration 10: Self-play control (A1)

| | |
|---|---|
| Kind | self-play |
| Collected | 2026-11-30 to 2026-11-30: 65,097,002 positions, 606,855 games, 58 CPU hours, 3 accounts |
| Engine | 416a8a4 (master, TT prefetch) |
| Nodes per move | 5,000 |
| Openings | startpos + 8-14 random plies |
| Rules | 165a8e3 rules |

The self-play baseline for the vs-engine experiment: same engine and nodes as the SF19 iterations after it.

Used for: iter_100 = its first 50.3M positions: the A1 baseline net.

## Iteration 100: 50.3M of iteration 10

| | |
|---|---|
| Kind | subset |

Not collected: a fixed-size slice of iteration 10 so arm A1 trains on the same amount of data as the vs-engine arms.

Used for: A1 baseline net (64 hidden, 10 SB).

## Iteration 11: vs Stockfish 19, equal nodes (stopped)

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-30 to 2026-11-30: 800,962 positions, 14,160 games, 4 CPU hours, 3 accounts |
| Engine | 416a8a4 |
| Nodes per move | 5,000 |
| Opponent | Stockfish 19 at 5,000 nodes |
| EEternal's results | +635 =1,449 -12,076 (9.6% over 14,160 games) |

Equal nodes: EEternal scored ~10%, far too lopsided. Stopped early; the first iteration played by vs_driver (Rust game loop, client 1.8.0).

## Iteration 12: vs Stockfish 19, held at ~45%

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-30 to 2026-11-30: 64,160,815 positions, 933,140 games, 140 CPU hours, 3 accounts |
| Engine | 416a8a4 |
| Nodes per move | 5,000 |
| Opponent | Stockfish 19 at 1,500 nodes |
| EEternal's results | +321,913 =214,026 -397,201 (46.0% over 933,140 games) |
| Openings | startpos + 8-14 random plies, kept if within +-500 |

vs_target_datagen.py kept EEternal's score near 44.7% (the score of the best earlier arm, B45) by adjusting SF19's nodes between iterations.

Used for: SF19 arm (iterations 12+13+14): +55.2 ± 10.4 vs A1 in test 0479 (2090 games), the best arm.

## Iteration 13: vs Stockfish 19, held at ~45%

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-30 to 2026-11-30: 64,324,766 positions, 933,681 games, 142 CPU hours, 3 accounts |
| Engine | 416a8a4 |
| Nodes per move | 5,000 |
| Opponent | Stockfish 19 at 1,550 nodes |
| EEternal's results | +307,897 =214,279 -411,505 (44.5% over 933,681 games) |
| Openings | as iteration 12 |

Continuation of 12.

Used for: SF19 arm (iterations 12+13+14).

## Iteration 14: vs Stockfish 19, held at ~45%

| | |
|---|---|
| Kind | vs engine |
| Collected | 2026-11-30 to 2026-11-30: 45,640,522 positions, 663,262 games, 101 CPU hours, 3 accounts |
| Engine | 416a8a4 |
| Nodes per move | 5,000 |
| Opponent | Stockfish 19 at 1,550 nodes |
| EEternal's results | +218,933 =151,768 -292,561 (44.4% over 663,262 games) |
| Openings | as iteration 12 |

Ended early at ~46M to move on to the kings-in-the-centre book.

Used for: SF19 arm (iterations 12+13+14).

## Iteration 15: vs Stockfish 19 from kings-in-the-centre positions

| | |
|---|---|
| Kind | vs engine (book) |
| Collected | 2026-11-30 to 2026-11-30: 12,777,419 positions, 214,570 games, 30 CPU hours, 3 accounts |
| Engine | 416a8a4 |
| Nodes per move | 5,000 |
| Opponent | Stockfish 19 at 1,550 nodes |
| EEternal's results | +66,370 =55,224 -92,976 (43.8% over 214,570 games) |
| Openings | datagen_kings_centre.epd: 504k positions where EEternal's own score later collapsed by 250+ (mined from iterations 5-14), with a king still on the d/e file, queens on, middlegame material, |score| <= 200 |

Targets EEternal's biggest weakness found by blunder_report.py: it misjudges positions with uncastled kings. Started with client 1.9.0 picking random book lines (vs_driver --book), which repeated some; from 2026-11-30 (client 1.9.1, book_pass.py) the server hands out the book in order so every line is played once (EEternal White, then Black), and the iteration ends when the book is used up (~67M positions expected). Lines already played were read back from the stored games.

## Merged training files

Iterations are merged (and deduplicated) into one file before training: `server-pipeline/data/iter_<a>and<b>....vf`.

| File | Iterations | Games |
|---|---|---|
| iter_100.vf | 100 | 469k |
| iter_12and13and14.vf | 12, 13, 14 | 2.5M |
| iter_1and2.vf | 1, 2 | 39.5M |
| iter_1and2and3and4.vf | 1, 2, 3, 4 | 60.0M |
| iter_1and2and3and4and5and6and7and8and9.vf | 1, 2, 3, 4, 5, 6, 7, 8, 9 | 63.5M |
| iter_3.vf | 3 | 14.5M |
| iter_5.vf | 5 | 813k |
| iter_7.vf | 7 | 970k |
| iter_8.vf | 8 | 899k |
| iter_9.vf | 9 | 866k |
