export interface ErrorAction {
  href: string;
  label: string;
}

export interface ErrorPresentation {
  title?: string;
  message: string;
  action?: ErrorAction;
  technical?: string;
}

type ErrorDetails = Record<string, unknown>;

function providerName(credentialName: string): string {
  if (credentialName.startsWith('OPENAI_')) return 'OpenAI';
  if (credentialName.startsWith('ANTHROPIC_')) return 'Anthropic';
  if (credentialName.startsWith('GEMINI_') || credentialName.startsWith('GOOGLE_')) {
    return 'Google Gemini';
  }
  return 'Model';
}

function stringDetail(details: ErrorDetails, key: string): string | null {
  const value = details[key];
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function credentialFromTechnicalMessage(message: string): string | null {
  if (!message.startsWith('run_binding_missing:')) return null;
  return message.match(/workspace vault credential named `([^`]+)`/)?.[1]
    ?? message.match(/configured workspace vault value `([^`]+)`/)?.[1]
    ?? null;
}

/** Refusals whose server sentence already says what to do: the host cannot
 *  isolate tenant code, or an artifact does not match its build evidence. They
 *  are shown exactly as sent, even when the reason quotes an OS error that
 *  another rule below would otherwise reword. */
function isVerbatimRefusal(code: string | null, message: string): boolean {
  return code === 'run_isolation_unavailable' || code === 'run_artifact_mismatch'
    || message.includes('run_isolation_unavailable:') || message.includes('run_artifact_mismatch:');
}

/** Convert safe runtime diagnostics into copy a Studio user can act on. */
export function presentStudioError(
  message: string,
  details: ErrorDetails = {},
): ErrorPresentation {
  const code = stringDetail(details, 'code');
  if (isVerbatimRefusal(code, message)) return { message };
  const credentialName = code === 'run_binding_missing'
    ? stringDetail(details, 'credential_name')
    : credentialFromTechnicalMessage(message);

  if (credentialName) {
    return {
      title: `${providerName(credentialName)} credential required`,
      message: `Add ${credentialName} to the Credentials Vault, then run the project again.`,
      action: {
        href: '/console/credentials',
        label: 'Open Credentials Vault',
      },
      technical: message,
    };
  }

  if (code === 'run_binding_missing' || message.startsWith('run_binding_missing:')) {
    const bindingKey = stringDetail(details, 'binding_key')
      ?? message.match(/binding `([^`]+)`/)?.[1]
      ?? 'required runtime binding';
    return {
      title: 'Runtime configuration required',
      message: `Configure ${bindingKey} before running this project.`,
      technical: message,
    };
  }

  if (message.startsWith('pipeline_evidence_invalid:')
      && (message.includes('Permission denied') || message.includes('local build worker could not start'))) {
    return {
      title: 'Local build worker needs a restart',
      message: 'Studio was rebuilt while it was open. Restart Studio, then choose Build again.',
      technical: message,
    };
  }

  return { message };
}
