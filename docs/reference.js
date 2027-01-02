(() => {
  const input = document.getElementById('reference-search');
  const status = document.getElementById('matches-count');
  const sections = Array.from(document.querySelectorAll('#entries section'), section => ({
    section,
    link: document.querySelector('.reference-layout a[href="#' + section.id + '"]'),
    title: section.querySelector('h2').textContent.toLowerCase(),
    entries: Array.from(section.querySelectorAll('p, pre, h3'), element => ({
      element,
      text: element.textContent.toLowerCase().replace(/\s+/g, ' ')
    }))
  }));

  function search() {
    const words = input.value.trim().toLowerCase().split(/\s+/);
    let total = 0;
    for (const {section, link, title, entries} of sections) {
      let count = 0;
      for (const {element, text} of entries) {
        const match = words.every(word => title.includes(word) || text.includes(word));
        element.hidden = !match;
        if (match) count++;
      }
      section.hidden = count === 0;
      link.hidden = count === 0;
      total += count;
    }
    status.textContent = !input.value.trim() ? '' : total
      ? total + (total === 1 ? ' matching entry' : ' matching entries')
      : 'No matches. Try a shorter term or a diagnostic code.';
  }

  input.addEventListener('input', search);
  input.addEventListener('keydown', event => {
    if (event.key === 'Escape') {
      input.value = '';
      search();
    }
  });
  document.getElementById('search-box').hidden = false;
  search();
})();
