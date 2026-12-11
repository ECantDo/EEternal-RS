# Mined corrections: exploration data from the engine's own mistakes

The general idea that I wanted to try was mining for positions in the existing data to help create better data by
exploring different ideas for the engine. It worked nicely when the amount of data was low (more on that later), it did
not work very well for my larger nets - it did gain, but not by much.

## The idea

It worked exactly how it sounds; there were a few ways that I tried doing it, but they mainly boiled
down to the same idea. Find positions in the existing data where the engine was wrong, add that position to a
big Ol' opening book to start more data generation from.

The first method: This was a very fast way to find new positions; look for where the evaluation flipped; i.e. where
the network thought it was winning until it realized it wasn't. I didn't fully like this approach, since it only finds
positions when the engine itself figures out that it's wrong - not where it blunders. This was just an early idea; and
never really put into practice.

The second method: Getting slightly smarter, looking at the game results and where the engine is most confident at the
wrong score. This is better because it's looking at positions that are more likely to be blunders, but those positions
still likely come later in the game.

The third and last method: Game replay - if you have ever done like a [Chess.com](https://chess.com) game analysis, or
with [En-Croissant](https://encroissant.org/), the engine replayed games from the existing database. Now whenever the
engine found positions where the next move played in the game did not match the re-analyzed games, the re-evaluated next
move was mined, and put into an "opening" book. This method hasn't been tested yet (no datagen has been run from it),
since I am/was working on figuring out if the second method works.

## What came before: the branch book

Before mining for mistakes, I tried plain exploration. I took branch points from old games (iterations 12–14): half
where the evaluation was roughly equal and half where one side was ahead by 50–1000 cp. From each one, every reasonable
move (within 15% expected score of the best, up to 10 per position) became its own line in a book. None of this looked
at whether the engine was wrong; it just picked positions by evaluation and explored them.

The first time (iteration 17), those lines were played against Stockfish 19, and it went badly: trained on its own it
lost 74.5 Elo ([0492](./sprt_results_citations/mined_corrections_sprts.md#0492)), mixed in it lost 5.0
([0493](./sprt_results_citations/mined_corrections_sprts.md#0493)), and as a fine-tune it lost 13.6
([0494](./sprt_results_citations/mined_corrections_sprts.md#0494)). My best guess is that a 15%
window near equal positions still lets in real mistakes, and Stockfish punished every one of them, so the data was
mostly the engine losing.

The second time (iteration 18), the same book was played as **self-play**, and that worked: at 25% of the data it gained
+16.1 ± 10.0 ([0496](./sprt_results_citations/mined_corrections_sprts.md#0496)), confirmed at +10.0 ± 6.9
([0501](./sprt_results_citations/mined_corrections_sprts.md#0501)), on 64 HL nets with the same total amount of data as
the net it was tested against. At 50%, with the total still the same, the gain was gone
([0500](./sprt_results_citations/mined_corrections_sprts.md#0500), +0.3 ± 3.8).

That result is what got me to the mining: if exploring from random-ish positions helped, exploring from the positions
where the engine was actually wrong should help more.

## Mining the self-play

The general idea of the **Second Method** is to look for positions that are wrong/bad, 4 separate books were made from
this data: **Over**, **Under**, **Result**, and **Sample**.

Starting with **Sample**, since it is the easiest and simplest to explain; take a random sampling of positions and play
some other moves to "explore" more positions. It was only partly used: I stopped it early (iteration 21) and didn't (and
don't) want to follow through with the rest in favor of attempting to play with the third method. The 54.8M positions it
did produce are still in the training data for 0504–0506.

The next up is **Result**; this one is also unused in favor of wanting to mess around with the third method; and this is
basically the collection of positions from the first method; but mined during and using the same process of the second
method.

And lastly, the **Over**/**Under** methods; these two methods are basically exactly the same the only difference is that
Over is where the engine liked the position too much, where Under is where it doesn't like it enough. Both look at the
game result, and at each position in the game, if there is a position that is evaluated too highly (or too low, for
Under), it becomes a book start: the game starts at that position and is forced to play at least one move that wasn't
played originally (up
to 4 candidates within 10% of the best move), then plays out as self-play. Critically, those alternative moves are still
ones the engine rates as "good", so it explores different paths instead of just blundering.

| Iteration | Book                                        | Positions                 | Games | CPU time |
|-----------|---------------------------------------------|---------------------------|-------|----------|
| 19        | over (first 4M lines)                       | 397.0M                    | 4.5M  | 978 h    |
| 20        | under                                       | 331.3M                    | 4.1M  | 1,037 h  |
| 21        | sample (stopped early)                      | 54.8M                     | 678k  | 149 h    |
| 22        | rest of over (53.3M lines, paused at 28.9%) | ~2.3B at the 27% snapshot |       |          |

Since this table was made, more positions were mined during the training of the neural networks (I wanted to train
overnight, and it was close enough to 25% of total data); so as it stands: 30.9% of the book is complete; 2.57 Billion
positions; from the side playing the mined position's move, a 28.2% win rate, 27.5% draw rate, and a 44.2% loss rate.

## Results

Before getting into it, here is just a table of all the SPRTs testing this idea:

| Test                                                             | Net                                                | vs                     | Result               |
|------------------------------------------------------------------|----------------------------------------------------|------------------------|----------------------|
| [0501](./sprt_results_citations/mined_corrections_sprts.md#0501) | 64 HL: branch-book self-play mix (iteration 18)    | SF19 arm (12–14 only)  | **+10.0 ± 6.9** (H1) |
| [0502](./sprt_results_citations/mined_corrections_sprts.md#0502) | 512: iterations 1–4 + 4× iteration 19, 200 SB + ft | same recipe without 19 | **+4.1 ± 3.1** (H1)  |
| [0503](./sprt_results_citations/mined_corrections_sprts.md#0503) | that net                                           | master small           | +0.1 ± 3.8 (H0)      |
| [0504](./sprt_results_citations/mined_corrections_sprts.md#0504) | 512: 1–4 + 19–22 (22 at 17%)                       | base512_k419ft         | **+4.8 ± 3.8** (H1)  |
| [0505](./sprt_results_citations/mined_corrections_sprts.md#0505) | 512: same, 22 at 27%                               | base512_k419ft         | **+3.5 ± 2.6** (H1)  |
| [0506](./sprt_results_citations/mined_corrections_sprts.md#0506) | 1024: 1–4 + 19–22 (all of 22 so far)               | master big             | **+2.0 ± 3.8** (H1)  |

SPRT **501** comes from the step before the mining: the branch book (branch points from old games, every move within
15% of the best as its own line) played out as self-play (iteration 18). It's a 64 HL NNUE trained on 174M positions,
25% of them that branch data, against a net trained on the same amount of plain data (iterations 12–14). It showed some
good promise of being worth a roughly **10 Elo** gain. However, seeing the rest of the results, it seems that the gain
was due to the very little amount of data that I was working with to begin with.

Looking at tests 0502–0506, all of the Elo gains were not above 5 points; and all of those SPRTs needed more than
10,000 games to figure that out - not a decisive indication if you ask me. Specifically, looking at adding iteration 22
into the mix, to get a roughly 25% data distribution (same as 501), it seems like just the fact that I had more data was
giving better results rather than anything about the data. I never ran a same-size control without the mined
data though, so I can't say that for sure. I would have expected to see a bigger Elo difference if it
had made a bigger change.

Part of the reason why I believe that test 0501 showed the biggest Elo change is that it was mixing in "exploration"
data, showing it more of the positions it could reach; however, with the much larger data sets being added,
those explorations that it was trying to make were already being found in different games.

I don't have any specific data to back up this explanation, however, I feel like it does make sense due to the data I do
have showing that with less overall data, it worked decently. This strategy should show some promise for anyone trying
to train a relatively small NNUE; or where the time cost of generating the
data is very high and having more varied, exploration data is better.

## Other ways around it

I only have so much GPU time to give to this project, so there are many things that I do still want to try and verify;
it all just takes a lot of time, and I do want to make some known improvements to the engine too. Some of the things I
want to try are weighting the new data differently and re-labeling the existing data. The only problem is that I want to
be able to use my computer in the ~14 hours it takes to train a new NNUE.

---

# Conclusion

For anyone who is just here for the results of what I ***CURRENTLY*** know about this:

**Firstly**: If you have a small NNUE and you don't have a huge time budget; generate roughly 75% of the total data set
that you want to give to your NNUE to train on; then either during training or after the first batch, mine the data for
branch points (I used half where the evaluation is roughly equal, and half where one side is ahead by 50-1000 cp), take
every reasonable move from each one (within 15% expected score of the best) as its own line, and play those lines out as
**self-play** to generate the remaining 25%.

The gain I measured (+16.1, confirmed at +10.0) was at the same total size: the branch data replaced 25% of the plain
data rather than being added. However, I do recommend adding this 25% on top of whatever data you are planning to have -
this is not a requirement, I recommend doing it because more data (especially early on) is better.

***IMPORTANTLY***, do not make the branch data a majority of it; it is meant as an exploration signal on top of normal
data. At 25% it gained Elo, at 50% the gain was gone (even with plain data of the same size).

**Secondly**: It is not worth the time or effort to do the correction datagen when you have a lot of data (exact amount
is unknown) since your engine should be generating this "correction" data itself during normal self-play.

---

# Related

- [Datagen iterations](datagen_iterations.md): every iteration, including 16–22.
- Branch-point literature: Regret-Guided Search Control (arXiv 2602.20809), Go-Exploit (arXiv 2302.12359),
  KataGo's policy-surprise weighting.



