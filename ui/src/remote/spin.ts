import { motion } from "./motion";

/// One turn of the record.
const TURN_MS = 12_000;

/// The record that turns while music plays and runs out when it stops. The browser turns it by itself
/// (`Element.animate`), so it costs no frame of ours except while it gains or loses speed.
export class Spin {
  private turning: Animation | null = null;
  /// Where it stands, or stood when it began to turn. Between -180 and 180: the short way back to upright.
  private angle = 0;
  private speed = 0;
  private wanted = 0;
  private frame = 0;

  constructor(private readonly el: HTMLElement) {}

  /// `true` lets it turn, `false` lets it run out.
  play(on: boolean) {
    this.wanted = on && motion(1) > 0 ? 1 : 0;
    if (!this.turning) this.stand(this.angle);
    if (this.speed !== this.wanted && !this.frame) this.frame = requestAnimationFrame((now) => this.change(now, now));
  }

  /// Between record and cover: it stops, and stands upright at 1.
  upright(part: number) {
    this.stop();
    this.stand(this.angle * (1 - part));
    if (part === 1) this.angle = 0;
  }

  /// Stands still at once, where it is.
  stop() {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.speed = 0;
    this.wanted = 0;
    this.rest();
  }

  private rest() {
    if (!this.turning) return;
    this.angle = this.now();
    this.turning.cancel();
    this.turning = null;
    this.stand(this.angle);
  }

  private now(): number {
    const turned = this.angle + (Number(this.turning?.currentTime ?? 0) / TURN_MS) * 360;
    return ((((turned + 180) % 360) + 360) % 360) - 180;
  }

  private stand(angle: number) {
    this.el.style.rotate = angle ? `${angle.toFixed(2)}deg` : "";
  }

  private change(now: number, before: number) {
    const dt = Math.min(100, now - before);
    this.speed += (this.wanted - this.speed) * Math.min(1, dt / 170);
    if (Math.abs(this.wanted - this.speed) < 0.01) this.speed = this.wanted;
    if (!this.turning && this.speed > 0) {
      const turn = [{ rotate: `${this.angle}deg` }, { rotate: `${this.angle + 360}deg` }];
      this.turning = this.el.animate?.(turn, { duration: TURN_MS, iterations: Infinity }) ?? null;
    }
    if (this.speed === 0) this.rest();
    else if (this.turning) this.turning.playbackRate = this.speed;
    this.frame = this.speed === this.wanted ? 0 : requestAnimationFrame((next) => this.change(next, now));
  }
}
