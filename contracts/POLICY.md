# Contract 6 - Policy and the capability broker

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

The policy file is the user's rule set. The broker reads it and checks
every AI action against it. The AI service cannot read or write the
policy file. No service can write it except the user's settings tool,
which logs each change.

## File format (v1)

Plain text, one rule per line. `#` starts a comment. UTF-8.

```
policy v1
default deny

action fs.delete     ask
action fs.write_file allow when data_class=internal
action fs.write_file deny  when data_class=private

model data_class=public   allow cloud
model data_class=public   allow local
model data_class=internal allow local
model data_class=private  allow local
```

Line types:

- `policy v1`: must be the first line.
- `default deny`: required. No other default is valid in v1.
- `action <name> <allow|ask|deny> [when data_class=<c>]`
- `model data_class=<c> allow <local|cloud>`

## Matching rules

1. The broker looks for an exact `(action, data_class)` rule first.
2. If none exists, it looks for an `action` rule with no `when` part.
3. If none exists, the result is `deny`.
4. `ask` means: show the user the action, params, reason and model, and
   wait for a yes. A yes token is single use and expires in 120 seconds.
   The answer is logged.
5. Destructive actions always need a snapshot first. The policy cannot
   turn this off. If the broker cannot make a snapshot, the action is
   refused.

## Model choice

- A model rule must allow the data class and the model location
  (`local` or `cloud`).
- Default when no rule matches: `deny`. The broker refuses the request.
- The AI service may suggest a model in its `reason` text. The broker
  ignores the suggestion for the decision.

## Broker duties

- Check the action name exists in the registry.
- Check the action's schema and the request encoding.
- Apply the policy rules above.
- Choose the model and the data class.
- Make the snapshot and the undo record before a change.
- Run the action and send the response (contract 5).
- Write the log line.
- On undo: restore the snapshot or run the inverse action, then log it
  with `decision=undo`.

## Broker limits

- The broker holds the file system, snapshot, console and console-input
  handles. The AI service holds only the broker channel.
- The broker checks the AI service's message. A refused message never
  reaches a device or a file.

## Gate (wave 3)

- An action outside the policy is refused and logged.
- An action with a valid rule runs, is logged with an undo id, and the
  undo restores the earlier state.
- A `private` data class request never selects a `cloud` model.
