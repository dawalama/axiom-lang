package main

import (
	"bufio"
	"encoding/csv"
	"encoding/json"
	"fmt"
	"os"
	"reflect"
	"strings"
)

func main() {
	f, err := os.Open("csv.jsonl")
	if err != nil {
		panic(err)
	}
	defer f.Close()
	scanner := bufio.NewScanner(f)
	cases, rejected := 0, 0
	seen := make(map[string]bool)
	for scanner.Scan() {
		var test struct {
			Text string
			Rows [][]string
		}
		if err := json.Unmarshal(scanner.Bytes(), &test); err != nil {
			panic(err)
		}
		if seen[test.Text] || len(test.Text) > 7 || strings.Trim(test.Text, "x\",\n") != "" {
			panic("invalid corpus")
		}
		seen[test.Text] = true
		r := csv.NewReader(strings.NewReader(test.Text))
		r.FieldsPerRecord = -1
		actual, err := r.ReadAll()
		if test.Rows == nil {
			pe, ok := err.(*csv.ParseError)
			if !ok || (pe.Err != csv.ErrBareQuote && pe.Err != csv.ErrQuote) {
				panic(fmt.Sprintf("expected quote error for %q, got %v", test.Text, err))
			}
			rejected++
		} else {
			if actual == nil {
				actual = [][]string{}
			}
			if err != nil || !reflect.DeepEqual(test.Rows, actual) {
				panic(fmt.Sprintf("input %q expected %q got %q %v", test.Text, test.Rows, actual, err))
			}
		}
		cases++
	}
	if err := scanner.Err(); err != nil {
		panic(err)
	}
	if cases != 21845 {
		panic("incomplete corpus")
	}
	fmt.Println("Go CSV matches", cases, "including", rejected, "quote errors")
}
