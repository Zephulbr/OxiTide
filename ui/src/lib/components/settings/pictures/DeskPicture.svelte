<script lang="ts">
  /// A made-up desktop for Glass's pictures: dusk over hills, and a light window that the drawn
  /// OxiTide partly covers. Fills its parent. `bare` leaves the window out.
  let { bare = false }: { bare?: boolean } = $props();
</script>

<span class="desk" class:bare></span>

<style>
  .desk {
    position: absolute;
    inset: 0;
    display: block;
    background:
      radial-gradient(60% 45% at 22% 104%, #1f5a63 0 60%, transparent 61%),
      radial-gradient(75% 55% at 84% 112%, #174450 0 62%, transparent 63%),
      radial-gradient(26% 34% at 70% 30%, #ffd9a0, transparent),
      linear-gradient(170deg, #40589c 5%, #a0628e 52%, #e59a6c 86%);
  }
  .desk:not(.bare)::after {
    content: "";
    position: absolute;
    top: 34%;
    left: 40%;
    width: 57%;
    height: 56%;
    border-radius: 4px;
    background:
      linear-gradient(#cfd6de 0 13%, transparent 13%),
      repeating-linear-gradient(transparent 0 7px, #b9c2cc 7px 9px) 12% 60% / 70% 62% no-repeat,
      #f3f5f7;
    box-shadow: 0 3px 10px rgb(0 0 0 / 0.35);
  }
</style>
