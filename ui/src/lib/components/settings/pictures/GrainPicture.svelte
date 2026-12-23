<script lang="ts">
  /// The film grain over a picture. Stronger than the app's 4.5 %, or it would not show at this
  /// size. Fills its parent.
</script>

<span class="grainy"></span>

<style>
  .grainy {
    position: absolute;
    inset: 0;
    display: block;
    background: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='140' height='140'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='0.9' numOctaves='2' stitchTiles='stitch'/%3E%3C/filter%3E%3Crect width='140' height='140' filter='url(%23n)'/%3E%3C/svg%3E");
    opacity: 0.15;
  }
</style>
