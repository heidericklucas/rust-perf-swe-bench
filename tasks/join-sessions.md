# Session correlation is slow as event volume grows

## Problem Statement

The endpoint that correlates a batch of events to their sessions by key gets
dramatically slower as the number of events and sessions grows — response time
climbs far faster than the input does. It must return, for each session, the ids
of every event that shares its key (a session may match many events), sorted and
deterministic, without changing those results.
