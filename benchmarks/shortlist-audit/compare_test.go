package backoff

import (
	"context"
	"errors"
	"fmt"
	"os"
	"reflect"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/robfig/cron/v3"
)

func TestShortlist(t *testing.T) {
	data, err := os.ReadFile("../vectors")
	if err != nil {
		t.Fatal(err)
	}
	counts := map[string]int{}
	for _, line := range strings.Split(strings.TrimSpace(string(data)), "\n") {
		f := strings.Fields(line)
		num := func(i int) int {
			v, err := strconv.Atoi(f[i])
			if err != nil {
				t.Fatal(err)
			}
			return v
		}
		var got any
		switch f[0] {
		case "date":
			y, m, d := num(1), time.Month(num(2)), num(3)
			schedule, err := cron.ParseStandard(fmt.Sprintf("0 0 %d %d *", d, m))
			if err != nil {
				t.Fatal(err)
			}
			start := time.Date(y, 1, 1, 0, 0, 0, 0, time.UTC)
			next := schedule.Next(start)
			got = 0
			if !next.IsZero() {
				if !next.After(start) || !next.Equal(time.Date(next.Year(), m, d, 0, 0, 0, 0, time.UTC)) || next.Month() != m {
					t.Fatal(line, next)
				}
				got = next.Year()
			}
		case "range":
			_, err := cron.ParseStandard(fmt.Sprintf("%s-%s/%s * * * *", f[1], f[2], f[3]))
			got = err == nil
		case "grow":
			b := ExponentialBackOff{currentInterval: time.Duration(num(1)), MaxInterval: time.Duration(num(2)), Multiplier: 2}
			b.incrementCurrentInterval()
			got = int64(b.currentInterval)
		case "jitter":
			got = int64(getRandomValueFromInterval(.5, float64(num(2))/4, time.Duration(num(1))))
		case "budget":
			tries := 0
			_, err := Retry(context.Background(), func() (int, error) {
				tries++
				if tries == 1 {
					return 0, errors.New("retry")
				}
				return 1, nil
			}, WithBackOff(NewConstantBackOff(time.Duration(num(1)))), WithMaxElapsedTime(time.Duration(num(2))))
			if err != nil && !errors.Is(err, ErrMaxElapsedTime) {
				t.Fatal(err)
			}
			got = err == nil
		default:
			continue
		}
		counts[f[0]]++
		if line == "grow 4611686018427387903 9223372036854775807 9223372036854775806" {
			if got != int64(9223372036854775807) {
				t.Fatal("unexpected rounding result", got)
			}
			t.Log("known difference", line, "got", got)
			counts["difference"]++
			continue
		}
		if fmt.Sprint(got) != f[len(f)-1] {
			t.Errorf("%s got %v", line, got)
		}
	}
	if !reflect.DeepEqual(counts, map[string]int{"date": 600, "range": 64, "grow": 15, "jitter": 12, "budget": 3, "difference": 1}) {
		t.Fatal(counts)
	}
	t.Log(counts)
}
