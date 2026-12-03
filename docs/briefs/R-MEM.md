# Establish reproducible cold and warm memory baselines

**Outcome.** Published budgets use cold peak process RSS as the primary figure with Linux PSS alongside and independently labeled warm results.

**Facts at `4feeb7c3`.** [The budgets](../PARITY-PLAN.md#5-performance-budgets) mix RSS and PSS for the editor and record a 164 MiB cold empty-player peak. [measure_budgets.py](../../scripts/measure_budgets.py) reads Linux memory metrics. The numbers describe different workloads and cannot identify a cause.

1. Define process scope, sampling interval, high-water versus instantaneous readings, units and what is cold (app profile/cache, shader state and OS page cache). Preserve differences between editor/hub, Basic 3D and empty player. Do not disrupt the user's OS caches.
2. Run matched fresh and warm release trials. Report cold peak process RSS and separately labeled Linux PSS with its sampling point. Record hardware, build, content and run spread. Update the performance table and document a reproducible command.
3. Use these results as baseline for clip/mesh work. Record exceedances rather than changing targets or minimum hardware to pass. Verify units and metric selection with a focused parser/summary check.

**Sample.** Basic 3D editor and a minimal built game. Use a private test environment.
