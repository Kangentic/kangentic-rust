// Asks a server, and keeps the answers by their address.
window.answers = {};
window.ask = (url, how) => {
  delete window.answers[url];
  fetch(url, how)
    .then(async (answer) => [answer.status, answer.statusText, answer.headers.get('content-type'), await answer.text()])
    .catch((error) => error.name)
    .then((said) => { window.answers[url] = said; });
};
