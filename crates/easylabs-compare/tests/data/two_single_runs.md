# Run comparison

2 variants, 2 runs.

## Runs

| Variant | Run | Seed | State | Steps | First loss | Best loss | Last loss | Last learning rate |
|---|---|---|---|---|---|---|---|---|
| A | A-run | 1 | finished | 4 of 4 | 4 (step 1) | 1 (step 4) | 1 (step 4) | 0.025 |
| B | B-run | 1 | finished | 4 of 4 | 4 (step 1) | 0.5 (step 4) | 0.5 (step 4) | 0.025 |

## What differs between the variants

- **A** and **B**: These two runs differ only in the learning rate (0.001 against 0.003).

## Numbers

Compared over steps 1 to 4, the steps every run has a loss for. The verdicts rest on the training loss of a single batch, at step 4.

Every loss in this report is a training loss: the loss of a step on its one training batch, taken before the step changed the model. It says nothing about unseen data: a lower one can also mean that a variant learned its training data by heart. The loss on unseen data is not in this report.

### Loss at the same step

| Step | A | B |
|---|---|---|
| 4 | 1 | 0.5 |

### Score of each run

| Variant | Run | Seed | Final loss | Area under the curve | Mean loss |
|---|---|---|---|---|---|
| A | A-run | 1 | 1 | 7.5 | 2.5 |
| B | B-run | 1 | 0.5 | 5.25 | 1.75 |

### Variants

| Variant | Runs | Mean | Spread (standard deviation) | Interval of the mean at 95% |
|---|---|---|---|---|
| A | 1 | 1 | - | - |
| B | 1 | 0.5 | - | - |

Each interval of the mean is about one variant alone, at 95%, and is not adjusted for several comparisons. The verdicts below rest on intervals of the differences instead, each at the level it states.

### Who leads

- step 1: equal
- steps 2 to 4: **B** has the lowest loss

The lead changed hands once. With single runs, who is ahead at a step can be luck.

## Verdict

The verdicts are about the training loss, not about which model is better on unseen data.

- **A** and **B**: **not established**. Each variant needs at least 3 runs with different seeds, there are 1 and 1. Seen: A scores 1 and B scores 0.5, a difference of -0.5 (B minus A), which the seed alone could have caused.

Method: the score of each run is the training loss of a single batch, at step 4. The spread of a variant is the sample standard deviation (divisor n - 1), and its interval is Student's t interval of the mean, two-sided, at 95% and not adjusted for several comparisons. Differences are judged with Welch's t interval for the difference of the mean scores, or with the paired t interval when runs with the same seed are declared pairs, two-sided, at the level stated per pair; with several pairs the risk is shared among the pairs of this comparison (Bonferroni), which does not cover a choice made afterwards among several comparisons, scores or smoothings. A variant is named better only if that interval lies on one side of 0 and the difference is larger than the spread of either variant. No verdict is given for a variant whose runs all give the same score (it has no spread), for runs that did not reach their planned end, or for variants that share seeds without a stated design. The method assumes that the mean score is roughly normal over seeds; with a handful of runs that cannot be checked. An interval is not proof, and a difference that is statistically clear can still be too small to matter.
