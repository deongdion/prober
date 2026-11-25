# (review 197) Constructors that only throw: each helper takes the next free name (of the
# class's methods, its supertypes' and the helpers before).
.class public Lt/smali/ThrNm2;
.super Lt/smali/ThrNm;
.method public constructor <init>()V
    .registers 2
    const/4 v0, 0
    throw v0
.end method
.method public constructor <init>(I)V
    .registers 2
    const/4 v0, 0
    throw v0
.end method
