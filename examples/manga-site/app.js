// Show the user where the page is currently being served from.
const here = document.getElementById("here");
if (here) here.textContent = window.location.href;

// Lightbox: click the comic to zoom; click anywhere or press Esc to close.
const page    = document.getElementById("page");
const box     = document.getElementById("lightbox");
const boxImg  = document.getElementById("lightbox-img");
const close   = document.getElementById("lightbox-close");

function openBox() {
  boxImg.src = page.currentSrc || page.src;
  boxImg.alt = page.alt;
  box.hidden = false;
  document.body.style.overflow = "hidden";
}
function closeBox() {
  box.hidden = true;
  boxImg.src = "";
  document.body.style.overflow = "";
}
page  && page.addEventListener("click",  openBox);
box   && box.addEventListener("click",   closeBox);
close && close.addEventListener("click", (e) => { e.stopPropagation(); closeBox(); });
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !box.hidden) closeBox();
});
