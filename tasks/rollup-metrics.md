# Metric rollup recomputes normalization far too often

## Problem Statement

The metric-rollup step buckets a batch of events by a normalized key and counts
them. Under load it spends almost all its time in the normalization step, even
though the batch only ever contains a small, fixed set of distinct keys. Produce
the same bucket counts (sorted, deterministic) while doing the normalization work
proportional to the number of *distinct* keys, not the number of events.
