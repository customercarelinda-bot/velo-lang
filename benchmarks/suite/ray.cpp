#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
#include <cstdint>
#include <iostream>
#include <array>
#include <cmath>
#include <future>

struct Vec3 {
    double x, y, z;
};

static double radiance(double x, double y) {
    const Vec3 ray{x, y, 1.0};
    const double a = ray.x * ray.x + ray.y * ray.y + ray.z * ray.z;
    const double b = ray.x * 0.18 + ray.z * 2.25;
    const double disc = b * b - a * 4.2849;
    if (disc < 0.0) return 12.0;
    const double t = (b - std::sqrt(disc)) / a;
    const Vec3 normal{ray.x * t - 0.18, ray.y * t, ray.z * t - 2.25};
    const double light = (normal.x + normal.y * 2.0 - normal.z * 2.0) / 2.7;
    if (light <= 0.0) return 28.0;
    return 28.0 + 210.0 * light;
}

static double step(double state) {
    const double x = state * 48271.0;
    return x - std::floor(x / 2147483647.0) * 2147483647.0;
}

static double render(std::int64_t width, std::int64_t height, std::int64_t samples,
                     double seed, std::int64_t lane) {
    const double w = width, h = height, count = samples;
    double state = seed + lane * 23839.0;
    double sum = 0.0;
    for (std::int64_t row = lane; row < height; row += 4) {
        const double y = row;
        for (std::int64_t col = 0; col < width; ++col) {
            const double x = col;
            double color = 0.0;
            for (std::int64_t i = 0; i < samples; ++i) {
                state = step(state);
                const double jx = state / 2147483647.0;
                state = step(state);
                const double jy = state / 2147483647.0;
                const double u = (2.0 * (x + jx) - w) / h;
                const double v = (h - 2.0 * (y + jy)) / h;
                color += radiance(u, v);
            }
            sum += std::floor(color / count) * (y * w + x + 1.0);
        }
    }
    return sum;
}

int main() {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::int64_t w, h, n;
    double seed;
    if (!(std::cin >> w >> h >> n >> seed)) return 1;
    std::array<std::future<double>, 4> jobs;
    for (std::int64_t i = 0; i < 4; ++i)
        jobs[i] = std::async(std::launch::async, render, w, h, n, seed, i);
    double checksum = 0.0;
    for (auto& job : jobs) checksum += job.get();
    std::cout << static_cast<std::int64_t>(checksum) << '\n';
}
