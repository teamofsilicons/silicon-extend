/**
 * Loads what every command needs and runs nothing. Extend's agent imports it into a process that
 * then waits for its command, so the command doesn't pay for starting Node and loading the CLI
 * (crates/extend-agent/src/drivers/agent_device.rs, COMMAND_FROM_STDIN).
 */
// First, so EXTEND_ENGINE_* settings are in place before anything reads the environment.
import './extend-env.ts';
import './cli/process-entry.ts';
import './cli.ts';
