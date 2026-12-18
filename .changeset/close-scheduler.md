---
"@vegaforge/tollway-channels": minor
---

Add a background close scheduler (`createCloseScheduler`) that evaluates open channels with `shouldClose` and closes them with jittered, non-overlapping ticks, graceful shutdown, and `closeAll()` for session end.
