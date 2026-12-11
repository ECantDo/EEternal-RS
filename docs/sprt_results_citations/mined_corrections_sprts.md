# Mined Corrections

This is a list of full SPRT results relating to the [**Mined Corrections**](../mined_corrections.md) write up.

---

## 0492

```text
EEternalRS 0.3.7 vsexp sf19branch vs EEternalRS 0.3.7 vsexp sf19 [5f57d97 vs 5f57d97]
200,000 nodes, 16 MB hash, bounds [0, 5]
Exploration book (branch points from 12-14, half near 0, half 50-1000; every non-blunder move within 15% expected score 
as its own line): SF19branch (iteration 17 alone) vs the SF19 arm (12-14). 64-hidden nets, 10 SB. Fixed 200k nodes, 2000 
games

Games: 2008  (W 438, L 862, D 708)
nbPairs: 1004
Elo: -74.48 ± 10.57
nElo: -110.39 ± 15.20
Ptnml: [128, 336, 397, 118, 25]
LLR: -11.10 (-2.94, 2.94)
```

---

## 0493

```text
EEternalRS 0.3.7 vsexp sf19branchmix vs EEternalRS 0.3.7 vsexp sf19 [5f57d97 vs 5f57d97]
200,000 nodes, 16 MB hash, bounds [0, 5]
Exploration book (branch points from 12-14, half near 0, half 50-1000; every non-blunder move within 15% expected score 
as its own line): SF19branchmix (iteration 118: all of 17 + a 12-14 sample, same size as 12-14) vs the SF19 arm (12-14). 
64-hidden nets, 10 SB. Fixed 200k nodes, 2000 games

Games: 2002  (W 589, L 618, D 795)
nbPairs: 1001
Elo: -5.03 ± 9.73
nElo: -7.87 ± 15.22
Ptnml: [43, 248, 452, 211, 47]
LLR: -1.52 (-2.94, 2.94)
```

---

## 0494

```text
EEternalRS 0.3.7 vsexp sf19ftbranch vs EEternalRS 0.3.7 vsexp sf19ftctrl [5f57d97 vs 5f57d97]
200,000 nodes, 16 MB hash, bounds [0, 5]
Exploration book as a fine-tune: the SF19 net (64 hidden, 12-14, 10 SB) fine-tuned 2 SB (RESUME sb10, JIGGLE=1, WDL 0.5) 
on iteration 17 (branch book) vs the same fine-tune on 12-14. Fixed 200k nodes. SPRT [0, 5].

Games: 1718  (W 459, L 526, D 733)
nbPairs: 859
Elo: -13.56 ± 10.04
nElo: -22.20 ± 16.43
Ptnml: [37, 218, 406, 171, 27]
LLR: -3.02 (-2.94, 2.94) (failed)
```

---

## 0496

```text
EEternalRS 0.3.7 vsexp sf19selfmix vs EEternalRS 0.3.7 vsexp sf19 [5f57d97 vs 5f57d97]
200,000 nodes, 16 MB hash, bounds [0, 5]
Exploration book as SELF-PLAY (same book as 0493, EEternal vs itself, both sides scored): SF19selfmix (iteration 119: 
all of 18 + a 12-14 sample, same size as 12-14) vs the SF19 arm (12-14). 64-hidden nets, 10 SB. Fixed 200k nodes, 2000 
games

Games: 2008  (W 642, L 549, D 817)
nbPairs: 1004
Elo: 16.10 ± 9.96
nElo: 24.61 ± 15.20
Ptnml: [42, 200, 446, 255, 61]
LLR: 2.62 (-2.94, 2.94)
```

---

## 0500

```text
EEternalRS 0.3.7 vsexp sf19selfmix50 vs EEternalRS 0.3.7 vsexp sf19half [5f57d97 vs 5f57d97]
200,000 nodes, 16 MB hash, bounds [0, 5]
Same data size, with vs without branching: SF19selfmix50 (iteration 120: 87M, 50% self-play branch + 50% 12-14) vs 
SF19half (iteration 121: 87M, 12-14 only). 64-hidden nets, 10 SB. Fixed 200k nodes. SPRT [0, 5]. (vs the SF19 arm: 0498 
-18.2, 0499 -25.6)

Games: 16168  (W 5023, L 5011, D 6134)
nbPairs: 8084
Elo: 0.26 ± 3.76
nElo: 0.37 ± 5.36
Ptnml: [562, 1797, 3294, 1929, 502]
LLR: -3.04 (-2.94, 2.94) (failed)
```

---

## 0501

```text
EEternalRS 0.3.7 vsexp sf19selfmix vs EEternalRS 0.3.7 vsexp sf19 [5f57d97 vs 5f57d97]
200,000 nodes, 16 MB hash, bounds [0, 5]
Confirming 0496: SF19selfmix (iteration 119: 174M, 25% self-play branch + 75% 12-14) vs the SF19 arm (174M, 12-14 only). 
64-hidden nets, 10 SB. Fixed 200k nodes. SPRT [0, 5]. (0496: +16.1 +/- 10.0 in 2000 games)

Games: 4188  (W 1297, L 1176, D 1715)
nbPairs: 2094
Elo: 10.04 ± 6.91
nElo: 15.31 ± 10.52
Ptnml: [79, 491, 869, 540, 115]
LLR: 3.04 (-2.94, 2.94) (passed)
```

---

## 0502

```text
EEternalRS 0.3.8 base512 k419ft vs EEternalRS 0.3.8 base512 200ft20 [269695b vs 269695b]
200,000 nodes, 16 MB hash, bounds [0, 5]
Did iteration 19 help? 512 trained 200 SB on iterations 1-4 + 4 copies of iteration 19 (mined corrections, over), then 
20 SB on 3+115 vs the same recipe on 1-4 alone. Fixed 200k nodes. SPRT [0, 5].

Games: 16788  (W 4428, L 4232, D 8128)
nbPairs: 8394
Elo: 4.06 ± 3.11
nElo: 6.86 ± 5.26
Ptnml: [201, 2010, 3802, 2154, 227]
LLR: 3.09 (-2.94, 2.94) (passed)
```

---

## 0503

```text
EEternalRS 0.3.8 base512 k419ft vs EEternalRS 0.3.8 master small [269695b vs 269695b]
200,000 nodes, 16 MB hash, bounds [0, 5]
512 trained 200 SB on iterations 1-4 + 4 copies of iteration 19 (mined corrections, over), then 20 SB on 3+115 vs 
master's small net. Fixed 200k nodes. SPRT [0, 5].

Games: 11036  (W 2876, L 2872, D 5288)
nbPairs: 5518
Elo: 0.13 ± 3.84
nElo: 0.21 ± 6.48
Ptnml: [140, 1376, 2484, 1376, 142]
LLR: -3.08 (-2.94, 2.94) (failed)
```

---

## 0504

```text
EEternalRS 0.3.8 base512 k22tft vs EEternalRS 0.3.8 base512 k419ft [dc9d1d1 vs dc9d1d1]
200,000 nodes, 16 MB hash, bounds [0, 5]
Do the corrections help? 512 trained 200 SB on iterations 1-4 + 19, 20, 21 + iteration 22 so far (1.45B positions, one 
copy each), then 20 SB on 3+115, vs the standard (1-4 + four copies of 19, same recipe). Fixed 200k nodes. SPRT [0, 5].

Games: 11372  (W 3047, L 2891, D 5434)
nbPairs: 5686
Elo: 4.77 ± 3.78
nElo: 8.06 ± 6.39
Ptnml: [128, 1365, 2581, 1447, 165]
LLR: 3.05 (-2.94, 2.94) (passed)
```

---

## 0505

```text
EEternalRS 0.3.8 base512 k22bft vs EEternalRS 0.3.8 base512 k419ft [dc9d1d1 vs dc9d1d1]
200,000 nodes, 16 MB hash, bounds [0, 5]
Iteration 22 at ~25% of the mix: 512 trained 200 SB on iterations 1-4 + 19, 20, 21 + iteration 22 as of 1 am 2026-12-06 
(2.28B positions, one copy each), then 20 SB on 3+115, vs the standard. Fixed 200k nodes. SPRT [0, 5]. (0504 = the same 
with 22 at 17%: +4.8)

Games: 24324  (W 6367, L 6120, D 11837)
nbPairs: 12162
Elo: 3.53 ± 2.58
nElo: 5.98 ± 4.37
Ptnml: [310, 2872, 5556, 3109, 315]
LLR: 2.97 (-2.94, 2.94) (passed)
```

---

## 0506

```text
EEternalRS 0.3.8 base1024 k22ft vs EEternalRS 0.3.8 base1024 k115 [f0c75da vs f0c75da]
200,000 nodes, 16 MB hash, bounds [-5, 0]
The 1024 on everything: 200 SB on 1-4 + 19, 20, 21 + all of iteration 22 so far (2.41B positions of 22, paused at 28.9% 
of its book), then 20 SB on 3+115, vs master's big net. Fixed 200k nodes. SPRT [0, 5].

Games: 10148  (W 2582, L 2523, D 5043)
nbPairs: 5074
Elo: 2.02 ± 3.81
nElo: 3.59 ± 6.76
Ptnml: [96, 1191, 2447, 1238, 102]
LLR: 5.98 (-2.94, 2.94) (passed)
```