<script lang="ts">
  /// Hi-Fi Rack in miniature (the Mode tiles): the selector across the top, the component stack
  /// (deck, amp, playlists) on the left, the display beside it. `data-mode="rack"` gives it
  /// Rack's own materials and its amber lamp, so it is always dark, whatever the theme, as Rack
  /// is.
</script>

<span class="rack" data-sample data-mode="rack">
  <span class="unit selector"></span>
  <span class="unit deck"><span class="vfd"></span></span>
  <span class="unit amp"><span class="meter"></span><span class="meter"></span></span>
  <span class="unit playlists"></span>
  <span class="display"></span>
</span>

<style>
  .rack {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 10;
    overflow: hidden;
    contain: layout paint;
    border-radius: 6px;
    background: var(--rack-room);
    box-shadow: 0 0 0 1px var(--line);
    transition: none;
  }
  .rack span {
    position: absolute;
    display: block;
  }
  .unit {
    left: 3%;
    width: 31%;
    border-radius: 2px;
    background: linear-gradient(var(--rack-plate-hi), var(--rack-plate-base));
    box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.12);
  }
  .selector {
    top: 4%;
    width: 94%;
    height: 12%;
  }
  .selector::after {
    content: "";
    position: absolute;
    top: 34%;
    right: 20%;
    left: 24%;
    height: 32%;
    background: repeating-linear-gradient(90deg, var(--rack-key-edge) 0 8%, transparent 8% 14%);
  }
  .deck {
    top: 19%;
    height: 36%;
  }
  .vfd {
    right: 8%;
    bottom: 12%;
    left: 8%;
    height: 34%;
    border-radius: 1px;
    background:
      repeating-linear-gradient(90deg, var(--rack-vfd) 0 3px, transparent 3px 6px) 14% 50% / 62% 40% no-repeat,
      var(--rack-vfd-bg);
  }
  .amp {
    top: 58%;
    height: 22%;
  }
  .meter {
    top: 18%;
    bottom: 18%;
    left: 8%;
    width: 38%;
    border-radius: 1px;
    background: linear-gradient(110deg, transparent 48%, var(--rack-vfd-bg) 48% 53%, transparent 53%), var(--rack-meter-ink);
  }
  .meter + .meter {
    left: 54%;
  }
  .playlists {
    top: 83%;
    height: 13%;
  }
  .display {
    top: 19%;
    right: 3%;
    bottom: 4%;
    left: 36.5%;
    border-radius: 2px;
    background: var(--surface-float);
    box-shadow: inset 0 0 0 1px var(--rack-key-edge);
  }
  .display::before {
    content: "";
    position: absolute;
    top: 9%;
    left: 6%;
    width: 36%;
    height: 6%;
    background: var(--rack-screen-text);
    opacity: 0.8;
  }
  .display::after {
    content: "";
    position: absolute;
    top: 27%;
    right: 6%;
    left: 6%;
    height: 56%;
    background: repeating-linear-gradient(var(--rack-vfd) 0 1px, transparent 1px 9px);
    opacity: 0.4;
  }
</style>