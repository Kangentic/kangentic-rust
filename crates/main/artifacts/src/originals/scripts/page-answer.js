(() => {
  const navigation = performance.getEntriesByType('navigation')[0];
  return {
    address: location.href,
    status: navigation ? navigation.responseStatus : 0,
    asksForPassword: [...document.querySelectorAll('input[type="password"]')].some((field) => field.getClientRects().length > 0),
  };
})()
