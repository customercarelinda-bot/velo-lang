from concurrent.futures import ProcessPoolExecutor
from math import floor, sqrt
import sys
from typing import NamedTuple


class Vec3(NamedTuple):
    x: float
    y: float
    z: float


def radiance(x, y):
    ray = Vec3(x, y, 1.0)
    a = ray.x * ray.x + ray.y * ray.y + ray.z * ray.z
    b = ray.x * 0.18 + ray.z * 2.25
    disc = b * b - a * 4.2849
    if disc < 0.0:
        return 12.0
    t = (b - sqrt(disc)) / a
    normal = Vec3(ray.x * t - 0.18, ray.y * t, ray.z * t - 2.25)
    light = (normal.x + normal.y * 2.0 - normal.z * 2.0) / 2.7
    if light <= 0.0:
        return 28.0
    return 28.0 + 210.0 * light


def step(state):
    x = state * 48271.0
    return x - floor(x / 2147483647.0) * 2147483647.0


def render(width, height, samples, seed, lane):
    w, h, count = float(width), float(height), float(samples)
    state = seed + lane * 23839.0
    total = 0.0
    for row in range(lane, height, 4):
        y = float(row)
        for col in range(width):
            x = float(col)
            color = 0.0
            for _ in range(samples):
                state = step(state)
                jx = state / 2147483647.0
                state = step(state)
                jy = state / 2147483647.0
                u = (2.0 * (x + jx) - w) / h
                v = (h - 2.0 * (y + jy)) / h
                color += radiance(u, v)
            total += floor(color / count) * (y * w + x + 1.0)
    return total


def main():
    w, h, n, seed = map(int, sys.stdin.buffer.readline().split())
    with ProcessPoolExecutor(max_workers=4) as pool:
        jobs = [pool.submit(render, w, h, n, float(seed), lane) for lane in range(4)]
        checksum = sum(job.result() for job in jobs)
    sys.stdout.buffer.write(f"{int(checksum)}\n".encode("ascii"))


if __name__ == "__main__":
    main()
