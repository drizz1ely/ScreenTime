(function () {
  var mode = "system";
  try {
    var saved = window.localStorage.getItem("screentime-theme");
    if (saved === "light" || saved === "dark" || saved === "system") {
      mode = saved;
    }
  } catch (e) {
    /* localStorage unavailable: fall back to system */
  }
  document.documentElement.setAttribute("data-theme", mode);
})();
