# ADR 0005: Simulation and replay instead of live execution

Status: Accepted
Date: 2026-12-18

## Context

To compare two versions of an agent, Ballast needs a record of what each did. There are three ways to get one: run the agent, import a record of a past run, or describe the behaviour and generate the record.

Running the agent from inside a regression gate means giving the gate credentials, a network path, a model and tools. The agents Ballast cares about change infrastructure and send data to other places. A gate that executes them can cause the very incidents it exists to prevent, and it is hard to run offline, in an untrusted pull request, or twice with the same result.

Importing a record of a real run is honest, but it needs real telemetry, which a project may not have yet, and which can only describe versions that have already run.

## Decision

Ballast never runs an agent. It provides two engines that work on data only:

- **The simulator** turns a scenario (a YAML description of an agent's tools, steps, failures and faults) into a trace. It runs on a deterministic clock that starts at zero, and draws randomness from a seeded SplitMix64 generator, so identical scenarios give byte-identical traces.
- **The replay engine** re-executes a recorded trace against its recorded responses, optionally injecting faults, and reports every place it departs from the recording.

Every simulated or replayed action carries the basis `simulated`, and every such trace carries a caveat stating that nothing real happened. A replay carries a second statement: it is not evidence of how a different model or agent version would behave.

Real executions enter through the OpenTelemetry importer, where they carry the basis `observed`. A real MCP client and optional model-provider adapters are possible future work, separate and opt-in.

## Consequences

- Ballast has no code path that can have a side effect on a real system. Running it on an untrusted trace, scenario or policy cannot trigger anything.
- Results are reproducible, offline and fast.
- The simulator can only show the consequences of behaviour someone wrote down. It cannot discover behaviour. A scenario that does not describe a regression will not show one. Ballast is honest about this in every report, but the limitation is real, and it is the central one in [limitations.md](../limitations.md).
- Scenarios must be written and maintained, and can drift away from the real agent.
- Replaying observed traces downgrades them to `simulated`. That is accurate, and it means a replay is a way to ask "what if this had failed", not a way to re-observe.
- The strongest gate, one that rests on `observed` evidence, needs real telemetry. `allowSimulated: false` expresses that requirement.
