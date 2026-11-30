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

| Iteration | Data     | Games     | Positions  | CPU time     |
|-----------|----------|-----------|------------|--------------|
| 4         | 5k, DFRC | 5.98M     | 601M       | 742 h        |
| 3         | 25k      | 14.5M     | 1,500M     | 8,955 h      |
| 2         | 5k       | 37.4M     | 4,350M     | 5,073 h      |
| 1         | 5k       | 2.17M     | 262M       | 327 h        |
| **Total** |          | **60.0M** | **6,713M** | **15,097 h** |

## EEternalRS datagen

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
