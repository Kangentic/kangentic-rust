new Promise((drawn) => { setTimeout(() => drawn(true), LONGEST); requestAnimationFrame(() => requestAnimationFrame(() => drawn(true))); })
