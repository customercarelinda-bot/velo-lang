#pragma once
#include <cstdint>
#include <cstdio>
#include <stdexcept>
#include <string>

class FastInput {
    unsigned char data[131072];
    size_t pos = 0, size = 0;

    int get() {
        if (pos == size) {
            size = std::fread(data, 1, sizeof data, stdin);
            pos = 0;
            if (size == 0) return EOF;
        }
        return data[pos++];
    }

    int first() {
        int c;
        do {
            c = get();
            if (c == EOF) throw std::runtime_error("unexpected EOF");
        } while (c <= ' ');
        return c;
    }

public:
    std::int64_t integer() {
        int c = first();
        const bool negative = c == '-';
        if (negative) c = get();
        std::int64_t x = 0;
        while (c >= '0' && c <= '9') {
            x = x * 10 + c - '0';
            c = get();
        }
        return negative ? -x : x;
    }

    std::string word() {
        std::string s;
        for (int c = first(); c > ' '; c = get()) s.push_back(static_cast<char>(c));
        return s;
    }
};
