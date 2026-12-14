document.addEventListener("DOMContentLoaded", function () {
  var button = document.querySelector("[data-copy-target]");
  if (!button) return;

  var targetId = button.getAttribute("data-copy-target");
  var target = targetId ? document.getElementById(targetId) : null;
  var status = document.getElementById("copy-status");
  if (!target) return;

  button.addEventListener("click", function () {
    var text = (target.textContent || "").trim();
    if (!text) return;

    function announce(message) {
      if (status) {
        status.textContent = message;
      }
    }

    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(
        function () {
          announce("Código copiado para a área de transferência.");
        },
        function () {
          announce("Selecione e copie o código manualmente.");
        }
      );
    } else {
      announce("Selecione e copie o código manualmente.");
    }
  });
});
