export function resendMailer(apiKey, from) {
  if (!apiKey || !from) return undefined;
  return async ({ email, purpose, code }) => {
    const action = purpose === 'verify' ? 'verify your email' : 'reset your password';
    const response = await globalThis.fetch('https://api.resend.com/emails', {
      method: 'POST',
      redirect: 'error',
      headers: { Authorization: 'Bearer ' + apiKey, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        from,
        to: [email],
        subject: 'Bridge Account security code',
        text: `Enter this single-use code in Bridge to ${action}:\n\n${code}\n\nIt expires in 15 minutes. If you did not request it, ignore this email.`,
      }),
    });
    if (!response.ok) throw new Error('Account email provider refused the message');
  };
}
