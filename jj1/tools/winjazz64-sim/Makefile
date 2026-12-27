# winjazz64-sim: headless JJ1 level simulation runner (GPL-2.0, see COPYING)
CXX ?= g++
CC ?= cc
OUT ?= $(HOME)/.cache/jazz4sdl/winjazz64-sim
CPPFLAGS = -DJJ1SIM_ONLY -Isrc -Iext/miniz
CXXFLAGS ?= -O2 -std=c++17 -w
SRC = $(wildcard src/jj1/sim/*.cpp) src/jj1/bonuslevel/jj1bonussim.cpp src/io/file.cpp src/io/log.cpp src/util.cpp src/main.cpp

$(OUT)/winjazz64-sim: $(SRC) $(OUT)/miniz.o
	mkdir -p $(OUT)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) -o $@ $(SRC) $(OUT)/miniz.o

$(OUT)/miniz.o: ext/miniz/miniz.c
	mkdir -p $(OUT)
	$(CC) -O2 -w -Iext/miniz -c -o $@ $<
