import { CopyButton } from "./CopyButton";

export const CLAUDE_LOGIN = "claude auth login";

/**
 * Signing in happens in Claude Code and on Anthropic's own page. The app only says how, because
 * third-party apps may not offer that login themselves.
 */
export function ClaudeSteps({ signedIn }: { signedIn: boolean }) {
  return (
    <>
      <ol className="group steps">
        <li className="row" data-done={signedIn}>
          <span className="row-text">
            {signedIn ? "Claude Code is signed in" : "Sign in from the terminal"}
            {!signedIn && (
              <small>
                <code>{CLAUDE_LOGIN}</code>
              </small>
            )}
          </span>
        </li>
        <li className="row">
          <span className="row-text">
            Send a message
            <small>
              Open <code>claude</code> in the terminal. Limits arrive with its answer
            </small>
          </span>
        </li>
      </ol>
      {!signedIn && (
        <CopyButton className="pill primary" text={CLAUDE_LOGIN} label="Copy command" />
      )}
      <p className="note">
        Limits need a Pro, Max or Ultra plan, and update only when you use Claude Code in the
        terminal.
      </p>
    </>
  );
}
