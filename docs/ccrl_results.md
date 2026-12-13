# CCRL Results

The games behind each version's rating in the readme's [Approx CCRL Blitz Elo](../readme.md#approx-ccrl-blitz-elo)
table: every opponent it played, that opponent's CCRL Blitz rating, and the result from EEternalRS's side.
`Estimate` is the rating that one opponent's games would give on their own; the version's rating pools all of
them, weighted by their error ([how](elo_calculation.md#computing-the-engine-elo)).

Time control: every table on this page is from `60+0.1` games (60 seconds, plus 0.1 seconds per move), 128MB hash.
[Read more about CCRL Testing](elo_calculation.md#ccrl-testing)

**Fun fact: Stormphrax 3.0.0 is weirdly bad against EEternalRS.** CCRL rates it 3485, but it plays against my engine
like
a ~3300 engine, while Stormphrax 2.0.0 (3476, nearly the same rating) behaves exactly like it should:

| Games (EEternalRS)   | vs Stormphrax 2.0.0     | vs Stormphrax 3.0.0         | Stormphrax 3.0.0 plays like |
|----------------------|-------------------------|-----------------------------|-----------------------------|
| 0.3.0, CCRL `60+0.1` | 57.0% (3525), 64 games  | **77.6%** (3701), 192 games | ~3316                       |
| 0.3.0, pool `10+0.1` | 65.9% (3590), 192 games | **80.5%** (3731), 192 games | ~3317                       |
| 0.2.6, CCRL `60+0.1` | -                       | **67.2%** (3609), 64 games  | ~3419                       |

(Score from EEternalRS's side, with the estimate that opponent alone gives in brackets; "plays like" is the rating
Stormphrax 3.0.0 would need for that score against the version's pooled rating.)

And it's not just a recent thing. Every `10+0.1` rating pool game against Stormphrax, all versions together
([elo_results.md](elo_results.md)):

| Opponent         | CCRL Elo | Versions            | Games | W – L – D (EEternalRS) | Score | Plays like |
|------------------|----------|---------------------|-------|------------------------|-------|------------|
| Stormphrax 1.0.0 | 3367     | 18 (0.1.6 to 0.3.0) | 2327  | 1211 – 422 – 694       | 67.0% | **~3253**  |
| Stormphrax 2.0.0 | 3476     | 15 (0.1.9 to 0.3.0) | 1242  | 295 – 514 – 433        | 41.2% | ~3498      |
| Stormphrax 3.0.0 | 3485     | 15 (0.1.9 to 0.3.0) | 2578  | 1067 – 645 – 866       | 58.2% | **~3363**  |

("Plays like" here averages each version's "plays like" number, weighted by its error.) So 3.0.0 consistently plays
about 120 Elo under its rating, and it turns out 1.0.0 does too, while 2.0.0 is right on (a little over, even).

Both are still in the pool and the CCRL averages, weighted like any other opponent, so they do pull the estimates up a
little. Possibly it's my builds (all three are built from source), **_or they just really don't like my engine_**.

## 0.4.0

Approx CCRL Blitz Elo: **3627 +/- 16**, 1218 games

| Opponent | CCRL Elo | Games | W | L | D | Score | Estimate |
|----------|----------|-------|---|---|---|-------|----------|
| `Pounce 3.0.0` | 3219 | 64 | 56 | 0 | 8 | 93.8% | 3689 +/- 142 |
| `StockNemo 5.7.0.0` | 3270 | 65 | 51 | 1 | 13 | 88.5% | 3624 +/- 102 |
| `Mantissa 3.7.2` | 3311 | 65 | 50 | 1 | 14 | 87.7% | 3652 +/- 97 |
| `Reckless 0.6.0` | 3377 | 64 | 46 | 3 | 15 | 83.6% | 3660 +/- 92 |
| `Avalanche 2.1.0` | 3391 | 64 | 47 | 0 | 17 | 86.7% | 3717 +/- 86 |
| `Stash 37.0` | 3419 | 64 | 41 | 8 | 15 | 75.8% | 3617 +/- 85 |
| `BlackCore 6.0` | 3438 | 64 | 40 | 3 | 21 | 78.9% | 3667 +/- 77 |
| `Reckless 0.7.0` | 3492 | 64 | 34 | 4 | 26 | 73.4% | 3669 +/- 68 |
| `Stockfish 10` | 3509 | 64 | 27 | 16 | 21 | 58.6% | 3569 +/- 71 |
| `Halogen 12` | 3525 | 64 | 28 | 4 | 32 | 68.8% | 3662 +/- 60 |
| `Stockfish 11` | 3563 | 64 | 29 | 12 | 23 | 63.3% | 3658 +/- 70 |
| `Viridithas 11.0.0` | 3570 | 64 | 26 | 11 | 27 | 61.7% | 3653 +/- 66 |
| `Koivisto 8.0` | 3590 | 64 | 18 | 11 | 35 | 55.5% | 3628 +/- 58 |
| `Viridithas 12.0.0` | 3600 | 64 | 20 | 16 | 28 | 53.1% | 3622 +/- 65 |
| `Stormphrax 5.0.0` | 3615 | 64 | 17 | 17 | 30 | 50.0% | 3615 +/- 63 |
| `Halogen 13` | 3620 | 64 | 14 | 19 | 31 | 46.1% | 3593 +/- 62 |
| `Viridithas 13.0.0` | 3638 | 64 | 9 | 16 | 39 | 44.5% | 3600 +/- 53 |
| `Stockfish 12` | 3655 | 64 | 12 | 23 | 29 | 41.4% | 3595 +/- 64 |
| `Stockfish 13` | 3660 | 64 | 9 | 28 | 27 | 35.2% | 3554 +/- 66 |

## 0.3.9

Approx CCRL Blitz Elo: **3610 +/- 16**, 1152 games

| Opponent | CCRL Elo | Games | W | L | D | Score | Estimate |
|----------|----------|-------|---|---|---|-------|----------|
| `Pounce 3.0.0` | 3219 | 64 | 51 | 1 | 12 | 89.1% | 3583 +/- 107 |
| `StockNemo 5.7.0.0` | 3270 | 64 | 49 | 0 | 15 | 88.3% | 3621 +/- 93 |
| `Mantissa 3.7.2` | 3311 | 64 | 53 | 0 | 11 | 91.4% | 3722 +/- 113 |
| `Reckless 0.6.0` | 3377 | 64 | 43 | 5 | 16 | 79.7% | 3614 +/- 86 |
| `Avalanche 2.1.0` | 3391 | 64 | 44 | 3 | 17 | 82.0% | 3655 +/- 86 |
| `Stash 37.0` | 3419 | 64 | 33 | 3 | 28 | 73.4% | 3596 +/- 65 |
| `BlackCore 6.0` | 3438 | 64 | 40 | 2 | 22 | 79.7% | 3675 +/- 75 |
| `Reckless 0.7.0` | 3492 | 64 | 31 | 10 | 23 | 66.4% | 3610 +/- 71 |
| `Stockfish 10` | 3509 | 64 | 28 | 12 | 24 | 62.5% | 3598 +/- 69 |
| `Halogen 12` | 3525 | 64 | 30 | 6 | 28 | 68.8% | 3662 +/- 65 |
| `Stockfish 11` | 3563 | 64 | 25 | 8 | 31 | 63.3% | 3658 +/- 62 |
| `Viridithas 11.0.0` | 3570 | 64 | 18 | 8 | 38 | 57.8% | 3625 +/- 54 |
| `Koivisto 8.0` | 3590 | 64 | 13 | 11 | 40 | 51.6% | 3601 +/- 53 |
| `Viridithas 12.0.0` | 3600 | 64 | 15 | 15 | 34 | 50.0% | 3600 +/- 59 |
| `Stormphrax 5.0.0` | 3615 | 64 | 16 | 21 | 27 | 46.1% | 3588 +/- 66 |
| `Halogen 13` | 3620 | 64 | 11 | 28 | 25 | 36.7% | 3525 +/- 68 |
| `Viridithas 13.0.0` | 3638 | 64 | 10 | 24 | 30 | 39.1% | 3561 +/- 63 |
| `Stockfish 12` | 3655 | 64 | 11 | 24 | 29 | 39.8% | 3583 +/- 64 |

## 0.3.0

Approx CCRL Blitz Elo: **3532 +/- 15**, 1216 games

| Opponent           | CCRL Elo | Games | W   | L  | D  | Score | Estimate    |
|--------------------|----------|-------|-----|----|----|-------|-------------|
| `Reckless 0.6.0`   | 3377     | 128   | 52  | 10 | 66 | 66.4% | 3495 +/- 42 |
| `Stash 37.0`       | 3419     | 192   | 83  | 39 | 70 | 61.5% | 3500 +/- 40 |
| `akimbo 0.7.0`     | 3471     | 128   | 43  | 26 | 59 | 56.6% | 3517 +/- 44 |
| `Stormphrax 2.0.0` | 3476     | 64    | 23  | 14 | 27 | 57.0% | 3525 +/- 66 |
| `Stormphrax 3.0.0` | 3485     | 192   | 118 | 12 | 62 | 77.6% | 3701 +/- 44 |
| `Reckless 0.7.0`   | 3492     | 192   | 57  | 49 | 86 | 52.1% | 3506 +/- 37 |
| `Stockfish 10`     | 3509     | 192   | 59  | 56 | 77 | 50.8% | 3514 +/- 38 |
| `Viridithas 9.0.0` | 3511     | 64    | 17  | 13 | 34 | 53.1% | 3533 +/- 59 |
| `Halogen 12`       | 3525     | 64    | 13  | 17 | 34 | 46.9% | 3503 +/- 59 |

## 0.2.6

Approx CCRL Blitz Elo: **3544 +/- 15**, 1856 games

| Opponent            | CCRL Elo | Games | W   | L  | D   | Score | Estimate    |
|---------------------|----------|-------|-----|----|-----|-------|-------------|
| `Wahoo 4.0.0`       | 3094     | 320   | 282 | 5  | 33  | 93.3% | 3551 +/- 60 |
| `Pounce 3.0.0`      | 3219     | 320   | 249 | 6  | 65  | 88.0% | 3565 +/- 43 |
| `StockNemo 5.7.0.0` | 3270     | 320   | 222 | 5  | 93  | 83.9% | 3557 +/- 35 |
| `Mantissa 3.7.2`    | 3311     | 320   | 209 | 17 | 94  | 80.0% | 3552 +/- 35 |
| `Stash 37.0`        | 3419     | 320   | 154 | 63 | 103 | 64.2% | 3521 +/- 32 |
| `Stormphrax 3.0.0`  | 3485     | 64    | 28  | 6  | 30  | 67.2% | 3609 +/- 63 |
| `Reckless 0.7.0`    | 3492     | 64    | 17  | 17 | 30  | 50.0% | 3492 +/- 63 |
| `Stockfish 10`      | 3509     | 64    | 23  | 20 | 21  | 52.3% | 3525 +/- 71 |
| `Viridithas 9.0.0`  | 3511     | 64    | 23  | 22 | 19  | 50.8% | 3516 +/- 72 |

## 0.2.1

Approx CCRL Blitz Elo: **3400 +/- 20**, 799 games

| Opponent            | CCRL Elo | Games | W   | L  | D  | Score | Estimate    |
|---------------------|----------|-------|-----|----|----|-------|-------------|
| `Wahoo 4.0.0`       | 3094     | 160   | 117 | 6  | 37 | 84.7% | 3391 +/- 57 |
| `Pounce 3.0.0`      | 3219     | 160   | 99  | 10 | 51 | 77.8% | 3437 +/- 48 |
| `StockNemo 5.7.0.0` | 3270     | 159   | 82  | 13 | 64 | 71.7% | 3431 +/- 43 |
| `Mantissa 3.7.2`    | 3311     | 160   | 58  | 33 | 69 | 57.8% | 3366 +/- 41 |
| `Stash 37.0`        | 3419     | 160   | 45  | 62 | 53 | 44.7% | 3382 +/- 44 |

## 0.2.0

Approx CCRL Blitz Elo: **3388 +/- 19**, 1000 games

| Opponent            | CCRL Elo | Games | W   | L  | D  | Score | Estimate    |
|---------------------|----------|-------|-----|----|----|-------|-------------|
| `Wahoo 4.0.0`       | 3094     | 200   | 158 | 5  | 37 | 88.2% | 3444 +/- 57 |
| `Pounce 3.0.0`      | 3219     | 200   | 113 | 20 | 67 | 73.2% | 3394 +/- 41 |
| `StockNemo 5.7.0.0` | 3270     | 200   | 97  | 26 | 77 | 67.8% | 3399 +/- 39 |
| `Mantissa 3.7.2`    | 3311     | 200   | 76  | 51 | 73 | 56.2% | 3355 +/- 39 |
| `Stash 37.0`        | 3419     | 200   | 57  | 80 | 63 | 44.2% | 3379 +/- 40 |

## 0.1.13

Approx CCRL Blitz Elo: **3344 +/- 21**, 800 games

| Opponent            | CCRL Elo | Games | W   | L  | D  | Score | Estimate    |
|---------------------|----------|-------|-----|----|----|-------|-------------|
| `Wahoo 4.0.0`       | 3094     | 160   | 115 | 13 | 32 | 81.9% | 3356 +/- 58 |
| `Pounce 3.0.0`      | 3219     | 160   | 78  | 24 | 58 | 66.9% | 3341 +/- 44 |
| `StockNemo 5.7.0.0` | 3270     | 160   | 63  | 32 | 65 | 59.7% | 3338 +/- 42 |
| `Mantissa 3.7.2`    | 3311     | 160   | 59  | 44 | 57 | 54.7% | 3344 +/- 44 |
| `Stash 37.0`        | 3419     | 160   | 42  | 75 | 43 | 39.7% | 3346 +/- 47 |

## 0.1.1

Approx CCRL Blitz Elo: **2943 +/- 18**, 1200 games

| Opponent         | CCRL Elo | Games | W   | L  | D   | Score | Estimate    |
|------------------|----------|-------|-----|----|-----|-------|-------------|
| `Reckless 0.4.0` | 2934     | 300   | 103 | 93 | 104 | 51.7% | 2946 +/- 32 |
| `Stash 24.0`     | 2880     | 300   | 126 | 87 | 87  | 56.5% | 2925 +/- 33 |
| `Boychesser`     | 2772     | 300   | 187 | 54 | 59  | 72.2% | 2938 +/- 38 |
| `Raphael 2.1`    | 2739     | 300   | 202 | 29 | 69  | 78.8% | 2967 +/- 39 |
