---
name: "Main"
type: "PROGRAM"
file: "/project/source.st"
start_line: 1
end_line: 7
variable_count: 2
dependencies_count: 1
dependents_count: 0
tags: ["program", "pou"]
schema_version: 2
---

# Main

**Type:** PROGRAM
**File:** `/project/source.st` (lines 1–7)

## Variables

| Direction | Name | Type | Default | Line |
| --- | --- | --- | --- | --- |
| VAR_INPUT | `mode` | `Mode` |  | 4 |
| VAR_INPUT | `worker` | `Worker` |  | 3 |
## Calls

Outgoing CALLS (1) from [[Main]]:

[[Worker]]
## Called by

_Nothing calls this POU yet._
## Source

```st
PROGRAM Main
VAR_INPUT
worker : Worker;
mode : Mode;
END_VAR
worker();
END_PROGRAM
```
