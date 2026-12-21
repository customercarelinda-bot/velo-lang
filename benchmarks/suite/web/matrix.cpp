#include <iostream>
using namespace std;

int main() {
    long long a[4], b[4];
    for (auto& x : a) cin >> x;
    for (auto& x : b) cin >> x;
    for (int i : {0, 2}) {
        long long row[2];
        for (int j = 0; j < 2; ++j)
            row[j] = a[i] * b[j] + a[i+1] * b[j+2];
        cout << row[0] << ' ' << row[1] << '\n';
    }
}
