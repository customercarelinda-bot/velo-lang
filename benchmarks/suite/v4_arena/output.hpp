#pragma once
#include <cstdio>
#include <exception>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

inline void binary_output() {
#ifdef _WIN32
    if (_setmode(_fileno(stdout), _O_BINARY) < 0)
        std::terminate();
#endif
}
