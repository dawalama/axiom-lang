(() => {
  const starter = document.querySelector('.starter');
  if (starter) {
    const choices = starter.querySelectorAll('[aria-controls]');
    const copy = starter.querySelector('.copy-btn');
    function show(choice) {
      for (const button of choices) {
        button.setAttribute('aria-pressed', String(button === choice));
        document.getElementById(button.getAttribute('aria-controls')).hidden = button !== choice;
      }
      const panel = document.getElementById(choice.getAttribute('aria-controls'));
      copy.dataset.copy = panel.querySelector('code').id;
      copy.textContent = panel.id === 'terminal-start' ? 'Copy commands' : 'Copy prompt';
    }
    for (const choice of choices) choice.addEventListener('click', () => show(choice));
    show(choices[0]);
    starter.querySelector('.starter-bar').hidden = false;
  }

  for (const button of document.querySelectorAll('[data-copy]')) {
    let timer;
    const labels = {};
    button.addEventListener('click', async () => {
      const key = button.dataset.copy;
      const target = document.getElementById(key);
      labels[key] ??= button.textContent;
      clearTimeout(timer);
      try {
        await navigator.clipboard.writeText(target.textContent);
        if (button.dataset.copy !== key) return;
        button.textContent = 'Copied!';
      } catch {
        if (button.dataset.copy !== key) return;
        window.getSelection().selectAllChildren(target);
        button.textContent = 'Text selected';
      }
      timer = setTimeout(() => {
        if (button.dataset.copy === key) button.textContent = labels[key];
      }, 1800);
    });
  }
})();
