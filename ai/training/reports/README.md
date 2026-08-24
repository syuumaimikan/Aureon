# Reports

JSON written by `aureon-train --recipe`. One file per batch run:

```
<recipe-name>-<UTC timestamp>.json
```

Each contains every instrument's outcome and the batch aggregates. Keep them:
comparing two runs is how you tell whether a change to the feature set or the
hyper-parameters actually helped, rather than trusting a single number.

`mean_skill_score` and `median_skill_score` are both reported on purpose. One
outlier can carry a mean by itself; when the two disagree sharply, the median
is the one to believe.

Reports are gitignored.
