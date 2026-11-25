# Classes nested by name alone (review 180): BnO$Y made from a static method and BnO$X
# from BnO$Y (static then): both static; BnP$X made from a static member class, BnR$X
# from a synthesized lambda class, BnS$X through super() from BnS$Z (static): static.
.class public Lt/smali/BnO;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static mkY()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnO$Y;
    invoke-direct {v0}, Lt/smali/BnO$Y;-><init>()V
    return-object v0
.end method
