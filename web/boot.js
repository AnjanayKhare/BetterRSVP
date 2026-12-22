// Bootstraps the compiled wasm-pack output from ./pkg/.
import init from '../pkg/better_rsvp.js';

init().catch((err) => {
  console.error('Failed to initialize BetterRSVP WASM module:', err);
  const status = document.getElementById('status');
  if (status) {
    status.textContent = 'Build the WASM package first: wasm-pack build --target web';
  }
});
