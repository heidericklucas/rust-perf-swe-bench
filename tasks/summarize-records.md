# Record summarization does redundant copying in a hot loop

## Problem Statement

The record-summarization pass walks a slice of records and accumulates a total
and a count. It copies more than it needs to on every iteration, so throughput
degrades on large batches even though each record is only ever read. Produce the
same total and count without the per-record copying.
