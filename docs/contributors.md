# CPU time contributors

Thank you to everyone who ran the datagen client and donated CPU time. Every NNUE net is trained on the positions
these machines played. I cannot easily express how thankful I am to everyone who so kindly donated their time to help
me out with this chess project!

I guess I can also thank myself ... kinda - I am a contributor, so might as well put myself in these lists too.

What each iteration is (engine, nodes, opponent, openings): [datagen_iterations.md](datagen_iterations.md).

Names are Discord usernames; some people ran more than one machine under separate accounts.
Games and positions are rounded. CPU time is the thread time the datagen client measured for its games (summed over
all of a machine's threads); the few batches from clients too old to report it count at that iteration's average.

## Totals per iteration

| Iteration | Data              | Games      | Positions   | CPU time     |
|-----------|-------------------|------------|-------------|--------------|
| 22        | 5k, book (paused) | 29.8M      | 2,577M      | 4,576 h      |
| 21        | 5k, book          | 0.68M      | 55M         | 149 h        |
| 20        | 5k, book          | 4.10M      | 331M        | 1,037 h      |
| 19        | 5k, book          | 4.51M      | 397M        | 978 h        |
| 18        | 5k, book          | 0.50M      | 43M         | 75 h         |
| 17        | 5k vs SF19, book  | 1.00M      | 47M         | 151 h        |
| 16        | 5k vs SF19, book  | 1.01M      | 58M         | 199 h        |
| 15        | 5k vs SF19, book  | 1.03M      | 61M         | 145 h        |
| 14        | 5k vs SF19        | 0.66M      | 46M         | 101 h        |
| 13        | 5k vs SF19        | 0.93M      | 64M         | 142 h        |
| 12        | 5k vs SF19        | 0.93M      | 64M         | 140 h        |
| 11        | 5k vs SF19        | 0.014M     | 0.80M       | 3.5 h        |
| 10        | 5k                | 0.61M      | 65M         | 58 h         |
| 9         | 4k vs SF12        | 0.87M      | 50M         | 154 h        |
| 8         | 2k vs Reckless    | 0.90M      | 50M         | 118 h        |
| 7         | 2k vs SF11        | 0.97M      | 50M         | 139 h        |
| 6         | 2.4k vs SF12      | 4.3k       | 0.25M       | 0.6 h        |
| 5         | 5k vs SF15        | 0.81M      | 50M         | 142 h        |
| 4         | 5k, DFRC          | 5.98M      | 601M        | 742 h        |
| 3         | 25k               | 14.5M      | 1,500M      | 8,955 h      |
| 2         | 5k                | 37.4M      | 4,350M      | 5,073 h      |
| 1         | 5k                | 2.17M      | 262M        | 327 h        |
| **Total** |                   | **109.3M** | **10,724M** | **23,406 h** |

## EEternalRS datagen

### Iteration 22 (2.58B positions, paused, as of 2026-12-09)

*5k self-play correcting every other move the engine overrated*

| Contributor      | Games     | Positions  | CPU time    |
|------------------|-----------|------------|-------------|
| ECanDo           | 11.9M     | 1,029M     | 1,498 h     |
| LukeCraft2       | 5.67M     | 490M       | 441 h       |
| Whiskey          | 5.24M     | 453M       | 595 h       |
| Stickman         | 3.84M     | 333M       | 951 h       |
| CiGaming-Servers | 2.55M     | 220M       | 963 h       |
| Apple            | 0.41M     | 36M        | 49 h        |
| LLucas           | 0.18M     | 16M        | 79 h        |
| **Total**        | **29.8M** | **2,577M** | **4,576 h** |

### Iteration 21 (55M positions, 2026-12-03)

*5k self-play from random positions (blind-spot check), stopped early*

| Contributor      | Games     | Positions | CPU time  |
|------------------|-----------|-----------|-----------|
| ECanDo           | 0.46M     | 37M       | 62 h      |
| Stickman         | 0.17M     | 14M       | 44 h      |
| CiGaming-Servers | 0.056M    | 4.5M      | 44 h      |
| **Total**        | **0.68M** | **55M**   | **149 h** |

### Iteration 20 (331M positions, 2026-12-03)

*5k self-play correcting moves the engine underrated*

| Contributor      | Games     | Positions | CPU time    |
|------------------|-----------|-----------|-------------|
| ECanDo           | 2.73M     | 221M      | 409 h       |
| Stickman         | 0.99M     | 80M       | 296 h       |
| CiGaming-Servers | 0.37M     | 30M       | 332 h       |
| LukeCraft2       | 2.4k      | 0.20M     | 0.2 h       |
| **Total**        | **4.10M** | **331M**  | **1,037 h** |

### Iteration 19 (397M positions, 2026-12-02)

*5k self-play correcting moves the engine overrated*

| Contributor      | Games     | Positions | CPU time  |
|------------------|-----------|-----------|-----------|
| ECanDo           | 2.77M     | 244M      | 389 h     |
| Stickman         | 0.92M     | 81M       | 257 h     |
| LukeCraft2       | 0.46M     | 40M       | 44 h      |
| CiGaming-Servers | 0.36M     | 32M       | 289 h     |
| **Total**        | **4.51M** | **397M**  | **978 h** |

### Iteration 18 (43M positions, 2026-12-01)

*5k self-play from the branch book*

| Contributor      | Games     | Positions | CPU time  |
|------------------|-----------|-----------|-----------|
| ECanDo           | 0.24M     | 20M       | 30 h      |
| LukeCraft2       | 0.23M     | 20M       | 20 h      |
| CiGaming-Servers | 0.035M    | 3.0M      | 26 h      |
| **Total**        | **0.50M** | **43M**   | **75 h**  |

### Iteration 17 (47M positions, 2026-12-01)

*5k data vs Stockfish 19 from the branch book*

| Contributor      | Games     | Positions | CPU time  |
|------------------|-----------|-----------|-----------|
| ECanDo           | 0.50M     | 23M       | 66 h      |
| LukeCraft2       | 0.43M     | 20M       | 36 h      |
| CiGaming-Servers | 0.070M    | 3.3M      | 48 h      |
| **Total**        | **1.00M** | **47M**   | **151 h** |

### Iteration 16 (58M positions, 2026-12-01)

*5k data vs Stockfish 19, kings-in-the-centre book again*

| Contributor      | Games     | Positions | CPU time  |
|------------------|-----------|-----------|-----------|
| ECanDo           | 0.53M     | 31M       | 90 h      |
| LukeCraft2       | 0.39M     | 22M       | 41 h      |
| CiGaming-Servers | 0.087M    | 5.0M      | 68 h      |
| **Total**        | **1.01M** | **58M**   | **199 h** |

### Iteration 15 (61M positions, 2026-11-30)

*5k data vs Stockfish 19 from kings-in-the-centre positions*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 0.52M     | 31M       | 94 h      |
| LukeCraft2  | 0.51M     | 30M       | 52 h      |
| **Total**   | **1.03M** | **61M**   | **145 h** |

### Iteration 14 (46M positions, 2026-11-30)

*5k data vs Stockfish 19, its nodes held at a ~45% score*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 0.35M     | 24M       | 65 h      |
| LukeCraft2  | 0.31M     | 21M       | 36 h      |
| **Total**   | **0.66M** | **46M**   | **101 h** |

### Iteration 13 (64M positions, 2026-11-30)

*5k data vs Stockfish 19, its nodes held at a ~45% score*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 0.50M     | 34M       | 91 h      |
| LukeCraft2  | 0.44M     | 30M       | 51 h      |
| **Total**   | **0.93M** | **64M**   | **142 h** |

### Iteration 12 (64M positions, 2026-11-30)

*5k data vs Stockfish 19, its nodes held at a ~45% score*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 0.49M     | 34M       | 90 h      |
| LukeCraft2  | 0.44M     | 30M       | 50 h      |
| **Total**   | **0.93M** | **64M**   | **140 h** |

### Iteration 11 (0.80M positions, 2026-11-30)

*5k data vs Stockfish 19 at equal nodes, stopped early*

| Contributor | Games      | Positions | CPU time  |
|-------------|------------|-----------|-----------|
| ECanDo      | 0.013M     | 0.71M     | 3.3 h     |
| LukeCraft2  | 1.6k       | 0.09M     | 0.3 h     |
| **Total**   | **0.014M** | **0.80M** | **3.5 h** |

### Iteration 10 (65M positions, 2026-11-30)

*5k self-play (control for the vs-engine tests)*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| LukeCraft2  | 0.34M     | 37M       | 29 h      |
| ECanDo      | 0.27M     | 28M       | 29 h      |
| **Total**   | **0.61M** | **65M**   | **58 h**  |

### Iteration 9 (50M positions, 2026-11-28)

*4k data vs Stockfish 12*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| LukeCraft2  | 0.47M     | 27M       | 53 h      |
| ECanDo      | 0.39M     | 23M       | 101 h     |
| **Total**   | **0.87M** | **50M**   | **154 h** |

### Iteration 8 (50M positions, 2026-11-28)

*2k data vs Reckless 0.7.0*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| LukeCraft2  | 0.51M     | 29M       | 40 h      |
| ECanDo      | 0.39M     | 22M       | 78 h      |
| **Total**   | **0.90M** | **50M**   | **118 h** |

### Iteration 7 (50M positions, 2026-11-28)

*2k data vs Stockfish 11*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| LukeCraft2  | 0.54M     | 28M       | 47 h      |
| ECanDo      | 0.43M     | 23M       | 91 h      |
| **Total**   | **0.97M** | **50M**   | **139 h** |

### Iteration 6 (0.25M positions, 2026-11-28)

*2.4k data vs Stockfish 12, aborted early*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| LukeCraft2  | 2.5k      | 0.14M     | 0.2 h     |
| ECanDo      | 1.9k      | 0.11M     | 0.3 h     |
| **Total**   | **4.3k**  | **0.25M** | **0.6 h** |

### Iteration 5 (50M positions, 2026-11-28)

*5k data vs Stockfish 15*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 0.43M     | 26M       | 93 h      |
| LukeCraft2  | 0.39M     | 24M       | 49 h      |
| **Total**   | **0.81M** | **50M**   | **142 h** |

### Iteration 4 (601M positions, 2026-11-01)

*5k data, DFRC (double Fischer random) openings*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 2.69M     | 271M      | 289 h     |
| LukeCraft2  | 1.82M     | 183M      | 131 h     |
| Parad0x     | 0.36M     | 37M       | 43 h      |
| Stickman    | 0.33M     | 33M       | 64 h      |
| LLucas      | 0.32M     | 32M       | 109 h     |
| Tomato      | 0.24M     | 24M       | 49 h      |
| Apple       | 0.15M     | 15M       | 16 h      |
| LLucasPi    | 0.065M    | 6.4M      | 41 h      |
| **Total**   | **5.98M** | **601M**  | **742 h** |

### Iteration 3 (1.5B positions, 2026-10-31)

*25k data*

| Contributor | Games     | Positions  | CPU time    |
|-------------|-----------|------------|-------------|
| ECanDo      | 7.31M     | 759M       | 3,886 h     |
| LukeCraft2  | 3.93M     | 405M       | 1,327 h     |
| LLucas      | 1.36M     | 141M       | 1,963 h     |
| Parad0x     | 0.59M     | 61M        | 330 h       |
| Stickman    | 0.58M     | 60M        | 586 h       |
| Yickie      | 0.46M     | 47M        | 259 h       |
| Apple       | 0.16M     | 16M        | 98 h        |
| LLucasPi    | 0.11M     | 11M        | 505 h       |
| **Total**   | **14.5M** | **1,500M** | **8,955 h** |

### Iteration 2 (4.35B positions, 2026-10-20)

*Mass 5k data*

| Contributor | Games     | Positions  | CPU time    |
|-------------|-----------|------------|-------------|
| Mr_Nano     | 20.1M     | 2,342M     | 3,506 h     |
| ECanDo      | 9.53M     | 1,109M     | 881 h       |
| LukeCraft2  | 4.27M     | 497M       | 281 h       |
| LLucas      | 1.35M     | 157M       | 201 h       |
| Purplers    | 1.06M     | 123M       | 58 h        |
| JTech       | 0.74M     | 86M        | 65 h        |
| LLucasPi    | 0.23M     | 27M        | 73 h        |
| iyici       | 0.070M    | 8.1M       | 7.8 h       |
| **Total**   | **37.4M** | **4,350M** | **5,073 h** |

### Iteration 1 (nets for [0.2.4](https://github.com/ECantDo/EEternal-RS/releases/tag/V0.2.4) and [0.2.5](https://github.com/ECantDo/EEternal-RS/releases/tag/V0.2.5))

*Wow ... go me!*

Just my own machines this time, before anyone else joined.

*5k data*

| Contributor | Games     | Positions | CPU time  |
|-------------|-----------|-----------|-----------|
| ECanDo      | 2.17M     | 262M      | 327 h     |
| **Total**   | **2.17M** | **262M**  | **327 h** |

## C++ engine's datagen network

The earlier distributed network, for the [C++ implementation](https://github.com/ECantDo/EEternal-Chess) (totals
over all its iterations; it didn't record CPU time).

| Contributor      | Positions |
|------------------|-----------|
| ECanDo           | 301M      |
| lucas            | 61M       |
| emberbot         | 24M       |
| JTech            | 23M       |
| StickmanCookies  | 12M       |
| StickmanCookies2 | 9.5M      |
| NoniraSilverTail | 8.6M      |
| Parad0x          | 6.3M      |
| Eren1st          | 2.6M      |
| LyxNyte          | 0.28M     |
| **Total**        | **448M**  |
